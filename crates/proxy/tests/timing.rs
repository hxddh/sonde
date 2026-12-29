//! A request's time as the program sees it: the proxy adds no wait of its
//! own to an answer, and a record's time ends when the program has the body.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bytes::Bytes;
use chrono::Utc;
use futures::StreamExt;
use http_body_util::StreamBody;
use hyper::body::Frame;
use hyper::service::service_fn;
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;
use reqlog::RequestLog;
use s3raw::sigv4::{self, SignInput};
use s3raw::{ClientConfig, Credentials, S3Client, StaticProvider};
use sonde_proxy::{Proxy, ProxyConfig};
use tokio::net::TcpListener;

/// A store answering `GET /data/<n>` with `n` bytes, sent in pieces of
/// 16 KiB as a store's do (each its own write). It checks no signature.
async fn store() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((s, _)) = listener.accept().await {
            let _ = s.set_nodelay(true);
            tokio::spawn(async move {
                let svc = service_fn(|r: Request<hyper::body::Incoming>| async move {
                    let n: usize = r.uri().path().rsplit('/').next().unwrap().parse().unwrap();
                    // (a store answers a request it has whole)
                    let _ = http_body_util::BodyExt::collect(r.into_body()).await;
                    let pieces = futures::stream::iter(
                        (0..n)
                            .step_by(16 << 10)
                            .map(move |at| Bytes::from(vec![b'x'; (16 << 10).min(n - at)])),
                    )
                    .then(|piece| async move {
                        tokio::task::yield_now().await;
                        Ok::<_, std::convert::Infallible>(Frame::data(piece))
                    });
                    Ok::<_, std::convert::Infallible>(
                        Response::builder()
                            .header("content-length", n.to_string())
                            .body(StreamBody::new(pieces))
                            .unwrap(),
                    )
                });
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(TokioIo::new(s), svc)
                    .await;
            });
        }
    });
    format!("http://{addr}")
}

async fn proxy(store: &str, log: RequestLog) -> Proxy {
    let cfg = ClientConfig::new("target", store, "us-east-1").unwrap();
    let creds = Arc::new(StaticProvider(Some(Credentials::new("k", "s", None))));
    let target = S3Client::new(cfg, creds, RequestLog::default()).unwrap();
    Proxy::start(target, log, ProxyConfig::default())
        .await
        .unwrap()
}

/// A GET of `path` as a program sends it, signed with the proxy's keys
/// when there is one.
fn get(host: &str, path: &str, keys: Option<(&str, &str)>) -> String {
    ask("GET", host, path, keys)
}

fn ask(method: &str, host: &str, path: &str, keys: Option<(&str, &str)>) -> String {
    let mut req = format!("{method} {path} HTTP/1.1\r\nhost: {host}\r\n");
    if let Some((key, secret)) = keys {
        let now = Utc::now();
        let date = now.format("%Y%m%dT%H%M%SZ").to_string();
        let headers = [
            ("host".to_string(), host.to_string()),
            (
                "x-amz-content-sha256".into(),
                sigv4::UNSIGNED_PAYLOAD.into(),
            ),
            ("x-amz-date".into(), date.clone()),
        ];
        let sig = sigv4::sign(
            &SignInput {
                method,
                canonical_uri: path,
                query: &[],
                headers: &headers,
                payload_hash: sigv4::UNSIGNED_PAYLOAD,
                region: "us-east-1",
                service: "s3",
                time: now,
            },
            &Credentials::new(key, secret, None),
        );
        req.push_str(&format!(
            "x-amz-content-sha256: {}\r\nx-amz-date: {date}\r\nauthorization: {}\r\n",
            sigv4::UNSIGNED_PAYLOAD,
            sig.authorization(key)
        ));
    }
    req.push_str("\r\n");
    req
}

/// Reads one answer's head and its body, `pace` between reads of `read`
/// bytes; the body's length.
fn answer(conn: &mut BufReader<TcpStream>, read: usize, pace: Duration) -> usize {
    let mut length = 0;
    loop {
        let mut line = String::new();
        conn.read_line(&mut line).unwrap();
        if line == "\r\n" {
            break;
        }
        if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            length = v.trim().parse().unwrap();
        }
    }
    let mut buf = vec![0; read];
    let mut got = 0;
    while got < length {
        let n = conn.read(&mut buf[..read.min(length - got)]).unwrap();
        assert!(n > 0, "the answer stopped after {got} of {length} bytes");
        got += n;
        if !pace.is_zero() {
            std::thread::sleep(pace);
        }
    }
    length
}

/// The median time of GETs of `sizes` on one kept-alive connection, as the
/// program waits for each: from sending the request to the body's last byte.
async fn round_trips(addr: String, sizes: Vec<usize>, keys: Option<(String, String)>) -> Duration {
    tokio::task::spawn_blocking(move || {
        let tcp = TcpStream::connect(&addr).unwrap();
        // the program's own side sends at once, as SDKs' do
        tcp.set_nodelay(true).unwrap();
        let mut conn = BufReader::new(tcp);
        let mut times = Vec::new();
        for n in sizes {
            let req = get(
                &addr,
                &format!("/data/{n}"),
                keys.as_ref().map(|(k, s)| (k.as_str(), s.as_str())),
            );
            let t = Instant::now();
            conn.get_mut().write_all(req.as_bytes()).unwrap();
            assert_eq!(answer(&mut conn, 64 << 10, Duration::ZERO), n);
            times.push(t.elapsed());
        }
        times.sort();
        times[times.len() / 2]
    })
    .await
    .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_proxy_adds_no_wait_to_an_answer_of_a_few_pieces() {
    let store = store().await;
    let log = RequestLog::default();
    let proxy = proxy(&store, log.clone()).await;
    let keys = proxy.client_keys();
    let keys = Some((keys.0.to_string(), keys.1.to_string()));
    // bodies of 8 to 64 KiB, the size of a file's footer, a page, a manifest
    let sizes: Vec<usize> = (0..24).map(|i| (8 + (i % 8) * 8) << 10).collect();
    let direct = round_trips(
        store.trim_start_matches("http://").into(),
        sizes.clone(),
        None,
    )
    .await;
    let via = round_trips(proxy.addr().to_string(), sizes.clone(), keys).await;
    assert!(
        via < direct + Duration::from_millis(10),
        "through sonde {via:?} a request, directly {direct:?}"
    );
    // and each record's time is the program's wait, not less
    let records = log.snapshot();
    assert_eq!(records.len(), sizes.len());
    let mut recorded: Vec<f64> = records.iter().map(|r| r.latency_ms).collect();
    recorded.sort_by(f64::total_cmp);
    let recorded = recorded[recorded.len() / 2];
    let waited = via.as_secs_f64() * 1000.0;
    assert!(
        (waited - recorded).abs() < 5.0,
        "the program waited {waited:.1} ms, the record says {recorded:.1} ms"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_records_time_covers_the_body_going_to_a_slow_reader() {
    let store = store().await;
    let log = RequestLog::default();
    let proxy = proxy(&store, log.clone()).await;
    let addr = proxy.addr().to_string();
    let (key, secret) = proxy.client_keys();
    let (key, secret) = (key.to_string(), secret.to_string());
    let n = 32usize << 20;
    let waited = tokio::task::spawn_blocking(move || {
        let tcp = TcpStream::connect(&addr).unwrap();
        tcp.set_nodelay(true).unwrap();
        let mut conn = BufReader::new(tcp);
        let req = get(&addr, &format!("/data/{n}"), Some((&key, &secret)));
        let t = Instant::now();
        conn.get_mut().write_all(req.as_bytes()).unwrap();
        // 64 KiB every millisecond or so: well over half a second
        assert_eq!(answer(&mut conn, 64 << 10, Duration::from_millis(1)), n);
        t.elapsed()
    })
    .await
    .unwrap();
    let records = log.snapshot();
    let record = &records[0];
    let waited = waited.as_secs_f64() * 1000.0;
    // (the last few MiB wait in the sockets' buffers for the program to read)
    assert!(
        record.latency_ms > waited * 0.75,
        "the program read for {waited:.0} ms, the record says {:.0} ms",
        record.latency_ms
    );
    assert_eq!(record.response_bytes, Some(n as u64));
    // and it was the program that was waited for, not the store (52.0)
    let taking = record.waited.taking as f64;
    assert!(
        taking > record.latency_ms * 0.5 && record.waited.sending == 0.0,
        "{taking:.0} of {:.0} ms said to be the program's",
        record.latency_ms
    );
}

/// A program that sends its request's headers and its body a while after is
/// what is waited for, in one request or in a body that comes in pieces: the
/// store's time is the rest (52.0).
#[tokio::test(flavor = "multi_thread")]
async fn the_time_a_body_takes_to_come_is_the_programs() {
    let store = store().await;
    let log = RequestLog::default();
    let proxy = proxy(&store, log.clone()).await;
    let (key, secret) = proxy.client_keys();
    let addr = proxy.addr().to_string();
    for pieces in [1usize, 4, 0] {
        let plain = ask("PUT", &addr, "/data/0", Some((key, secret)));
        let req = plain.replacen(
            "\r\n",
            &format!("\r\nContent-Length: {}\r\n", pieces * 1000),
            1,
        );
        let addr = addr.clone();
        tokio::task::spawn_blocking(move || {
            let tcp = TcpStream::connect(&addr).unwrap();
            tcp.set_nodelay(true).unwrap();
            let mut conn = BufReader::new(tcp);
            conn.get_mut().write_all(req.as_bytes()).unwrap();
            for _ in 0..pieces {
                std::thread::sleep(Duration::from_millis(80));
                conn.get_mut().write_all(&[b'x'; 1000]).unwrap();
            }
            answer(&mut conn, 1024, Duration::ZERO);
        })
        .await
        .unwrap();
        tokio::time::sleep(Duration::from_millis(50)).await;
        let records = log.snapshot();
        let r = records.last().unwrap();
        assert_eq!(r.status, Some(200), "{r:?}");
        let s = r.split();
        let slept = pieces as f64 * 80.0;
        // (a busy machine sleeps longer, and the store's part is small)
        assert!(s.program >= slept * 0.9, "{pieces}: {s:?}");
        assert!(s.store < 60.0, "{pieces}: {s:?}");
        assert!(pieces > 0 || s.program < 1.0, "{s:?}");
    }
}

/// Answers taken, on a connection left open and idle after each, are never
/// said not to have reached the program.
#[tokio::test(flavor = "multi_thread")]
async fn an_answer_the_program_took_is_never_said_unheard() {
    let store = store().await;
    let log = RequestLog::default();
    let proxy = proxy(&store, log.clone()).await;
    let (key, secret) = proxy.client_keys();
    let addr = proxy.addr().to_string();
    let mut idle = Vec::new();
    for (method, n) in [
        ("GET", 0),
        ("GET", 1),
        ("GET", 16 << 10),
        ("GET", 40_000),
        ("HEAD", 9),
        ("PUT", 0),
        ("DELETE", 0),
    ] {
        let req = ask(method, &addr, &format!("/data/{n}"), Some((key, secret)));
        let mut conn = TcpStream::connect(&addr).unwrap();
        conn.write_all(req.as_bytes()).unwrap();
        idle.push(conn);
    }
    tokio::time::sleep(Duration::from_millis(1500)).await;
    drop(idle);
    tokio::time::sleep(Duration::from_millis(200)).await;
    let records = log.list(&reqlog::Filter::default(), 100);
    assert_eq!(records.len(), 7);
    for r in &records {
        assert_eq!(r.rare().transport_error, None, "{r:?}");
        assert!(r.latency_ms < 1000.0, "{r:?}");
    }
}

/// A program that asks and asks and reads nothing: the answer that found no
/// room is said, with how long it waited; those before it are not.
#[tokio::test(flavor = "multi_thread")]
async fn an_answer_that_could_not_be_sent_is_said() {
    let store = store().await;
    let log = RequestLog::default();
    let proxy = proxy(&store, log.clone()).await;
    let (key, secret) = proxy.client_keys();
    let addr = proxy.addr().to_string();
    let req = ask("GET", &addr, "/data/16000", Some((key, secret)));
    let conn = TcpStream::connect(&addr).unwrap();
    let mut asking = conn.try_clone().unwrap();
    std::thread::spawn(move || while asking.write_all(req.as_bytes()).is_ok() {});
    // until no more are answered, and a while after
    let mut answered = 0;
    loop {
        tokio::time::sleep(Duration::from_millis(1300)).await;
        let now = log.list(&reqlog::Filter::default(), 100_000).len();
        if now == answered && now > 0 {
            break;
        }
        answered = now;
    }
    conn.shutdown(std::net::Shutdown::Both).unwrap();
    drop(conn);
    tokio::time::sleep(Duration::from_millis(500)).await;
    let records = log.list(&reqlog::Filter::default(), 100_000);
    let unheard = |r: &reqlog::Record| {
        let why = r.rare().transport_error.clone().unwrap_or_default();
        why.contains("did not reach the program")
    };
    let said: Vec<_> = records.iter().filter(|r| unheard(r)).collect();
    assert_eq!(said.len(), 1, "of {}", records.len());
    assert!(said[0].is_error() && said[0].latency_ms >= 1000.0);
}

/// Old boto3 asks for a `100 Continue` before an object of no bytes too, and
/// reads the connection's next answer wrong where none came: it is sent
/// before that answer, once, and before no other.
#[tokio::test(flavor = "multi_thread")]
async fn a_request_of_no_body_that_asks_to_go_on_is_told_to() {
    let store = store().await;
    let log = RequestLog::default();
    let proxy = proxy(&store, log.clone()).await;
    let (key, secret) = proxy.client_keys();
    let addr = proxy.addr().to_string();
    let plain = ask("PUT", &addr, "/data/0", Some((key, secret)));
    let asks = plain.replacen(
        "\r\n",
        "\r\nExpect: 100-continue\r\nContent-Length: 0\r\n",
        1,
    );
    let got = tokio::task::spawn_blocking(move || {
        let mut conn = BufReader::new(TcpStream::connect(&addr).unwrap());
        let limit = Some(Duration::from_secs(10));
        conn.get_ref().set_read_timeout(limit).unwrap();
        let mut lines = Vec::new();
        for req in [&asks, &plain, &asks] {
            conn.get_mut().write_all(req.as_bytes()).unwrap();
            // the status lines, to the end of the last one's head
            loop {
                let mut line = String::new();
                conn.read_line(&mut line).unwrap();
                let status = line.split(' ').nth(1).unwrap().to_string();
                lines.push(status.clone());
                while line != "\r\n" {
                    line.clear();
                    conn.read_line(&mut line).unwrap();
                }
                if status != "100" {
                    break;
                }
            }
        }
        lines
    })
    .await
    .unwrap();
    assert_eq!(got, ["100", "200", "200", "100", "200"]);
    assert_eq!(log.snapshot().len(), 3);
}
