//! What to try when a program sent sonde nothing: most clients read
//! `AWS_ENDPOINT_URL`, some need the endpoint said their own way. Said as
//! phrases, the same lines in the CLI (in English) and the app (in the
//! reader's language), the line of the client the command names first.

use serde::Serialize;

use crate::phrase::{Phrase, p};

/// One client's way of being pointed at sonde: its name and the way.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Way {
    pub id: &'static str,
    pub client: Phrase,
    pub how: Phrase,
}

/// What a run that sent nothing says: what happened, the sentence before the ways, the
/// ways of the clients its command names (none when it names none: the
/// sentence points to every client's in docs/recording.md), where the
/// others' are, the note on credentials after.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NoRequests {
    pub head: Phrase,
    pub intro: Phrase,
    pub ways: Vec<Way>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub more: Option<Phrase>,
    pub keys: Phrase,
}

/// Each client by the words of a command that name it, its id, and its
/// two phrases (`phrase.<key>` in the locale files).
const WAYS: &[(&[&str], &str, &str, &str)] = &[
    (
        &["docker", "podman"],
        "container",
        "pointedName.container",
        "pointed.container",
    ),
    (&["s5cmd"], "s5cmd", "pointedName.s5cmd", "pointed.s5cmd"),
    (
        &["duckdb"],
        "duckdb",
        "pointedName.duckdb",
        "pointed.duckdb",
    ),
    (
        &["rclone"],
        "rclone",
        "pointedName.rclone",
        "pointed.rclone",
    ),
    (
        &["pyarrow"],
        "pyarrow",
        "pointedName.pyarrow",
        "pointed.pyarrow",
    ),
    (&["aws"], "awscli", "pointedName.awscli", "pointed.awscli"),
    (
        &["python", "python3", "boto3"],
        "boto3",
        "pointedName.boto3",
        "pointed.boto3",
    ),
    (&["go"], "go", "pointedName.go", "pointed.go"),
    (
        &["java", "mvn", "gradle"],
        "java",
        "pointedName.java",
        "pointed.java",
    ),
    (
        &["spark-submit", "pyspark", "hadoop", "flink"],
        "s3a",
        "pointedName.s3a",
        "pointed.s3a",
    ),
    (&["trino"], "trino", "pointedName.trino", "pointed.trino"),
    (
        &["node", "npx", "npm", "bun", "deno"],
        "node",
        "pointedName.node",
        "pointed.node",
    ),
];

/// The words of a command, as a client's name would be among them: each
/// word's last part of a path, before its first dot, in lower case
/// (`/usr/bin/python3.12` is `python3`).
fn words_of(command: &[String]) -> Vec<String> {
    command
        .iter()
        .flat_map(|w| w.split_whitespace().map(str::to_string).collect::<Vec<_>>())
        .map(|w| {
            let w = w.rsplit(['/', '\\']).next().unwrap_or(&w).to_string();
            w.split('.').next().unwrap_or(&w).to_ascii_lowercase()
        })
        .collect()
}

/// What to try when `command` sent sonde nothing: the ways of the clients
/// its words name (the first named first), and where every other's is.
pub fn no_requests(command: &[String]) -> NoRequests {
    let words = words_of(command);
    let named =
        |(ws, ..): &&(&[&str], &str, &str, &str)| ws.iter().any(|n| words.iter().any(|w| w == n));
    let way = |&(_, id, client, how): &(&[&str], &'static str, &'static str, &'static str)| Way {
        id,
        client: p(client, &[]),
        how: p(how, &[]),
    };
    let ways: Vec<Way> = WAYS.iter().filter(named).map(way).collect();
    let (intro, more) = if ways.is_empty() {
        (p("noRequests.introAny", &[]), None)
    } else {
        (p("noRequests.intro", &[]), Some(p("noRequests.more", &[])))
    };
    NoRequests {
        head: p("noRequests.head", &[]),
        intro,
        ways,
        more,
        keys: p("noRequests.keys", &[]),
    }
}

/// A store that is not sonde a client of the program sent S3 requests to:
/// what is said of it, and how its client is pointed at sonde.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Gone {
    pub client: String,
    /// Its host; none where it is not known (DuckDB's).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    /// The program's line that sends to it, when it is known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
    /// `said` and `how` in English.
    pub text: String,
    pub said: Phrase,
    pub how: Phrase,
}

/// Where the program's S3 requests went that sonde did not see (52.0: a run
/// of a program with a client of its own endpoint said nothing of it, or
/// that it "sent no S3 request"), a client at a line of a store once.
pub fn elsewhere(vitals: &crate::vitals::Vitals, records: &[reqlog::Record]) -> Vec<Gone> {
    let duckdb = || {
        (records.iter())
            .filter_map(|r| crate::episode::header(r, "user-agent"))
            .any(|ua| ua.to_ascii_lowercase().contains("duckdb"))
    };
    let mut out: Vec<Gone> = Vec::new();
    for e in &vitals.elsewhere {
        // (its line may name an endpoint sonde's: its requests say so)
        if e.host.is_empty() && duckdb() {
            continue;
        }
        let client = sonde_proxy::callers::client(&e.agent);
        let how = match client.as_deref() {
            Some("boto3" | "botocore" | "aiobotocore" | "s3fs") => "elsewhere.boto3",
            Some("aws-sdk-js") => "elsewhere.node",
            Some("minio" | "minio-py" | "minio-js") => "elsewhere.minio",
            Some("DuckDB") => "elsewhere.duckdb",
            _ => "elsewhere.any",
        };
        let client = client.unwrap_or_else(|| "S3".into());
        let place = e.at.split(sonde_proxy::callers::FRAMES).next();
        let place = place.filter(|p| !p.is_empty()).map(str::to_string);
        let of = [
            ("client", client.clone()),
            ("place", place.clone().unwrap_or_default()),
            ("host", e.host.clone()),
        ];
        let said = match (&place, e.host.is_empty()) {
            (Some(_), true) => p("elsewhere.unread", &of[..2]),
            (None, true) => p("elsewhere.unread.any", &of[..1]),
            (Some(_), false) => p("elsewhere.said", &of),
            (None, false) => p("elsewhere.said.any", &[of[0].clone(), of[2].clone()]),
        };
        let how = p(how, &[]);
        let gone = Gone {
            text: format!("{} {}", said.en(), how.en()),
            host: (!e.host.is_empty()).then(|| e.host.clone()),
            client,
            place,
            said,
            how,
        };
        if !out.contains(&gone) {
            out.push(gone);
        }
    }
    out
}

/// What a run on the built-in demo store that sent nothing says: that
/// alone (its program was the reader's to point, not a client's to set).
pub fn no_requests_demo() -> Phrase {
    p("noRequests.demo", &[])
}

/// What a run says that has none of its program's requests, when it is known
/// where they went ([`elsewhere`]).
pub fn no_requests_elsewhere(gone: &[Gone]) -> Phrase {
    // (of DuckDB's it is known that it would not come here, not that it was sent)
    let sent = gone.iter().any(|g| g.host.is_some());
    p(
        ["noRequests.head", "noRequests.elsewhere"][sent as usize],
        &[],
    )
}

impl NoRequests {
    /// In English, as the CLI says it: the sentence, a way a line (its
    /// client in a column of its own), the note.
    pub fn en(&self) -> String {
        let mut lines = vec![format!("{} {}", self.head.en(), self.intro.en())];
        lines.extend(
            self.ways
                .iter()
                .map(|w| format!("  {:<20}{}", w.client.en(), w.how.en())),
        );
        lines.extend(self.more.as_ref().map(Phrase::en));
        lines.push(self.keys.en());
        lines.join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn first(c: &str) -> &'static str {
        let words: Vec<String> = c.split_whitespace().map(String::from).collect();
        no_requests(&words).ways[0].id
    }

    #[test]
    fn a_client_of_an_endpoint_of_its_own_is_said_with_its_line_and_its_way() {
        use crate::vitals::{Elsewhere, Line, PlacesLine, Vitals};
        let gone = |agent: &str, host: &str, at: &str| Elsewhere {
            agent: agent.into(),
            host: host.into(),
            at: at.into(),
        };
        let mut v = Vitals::default();
        let boto = "Boto3/1.40.1 md/Botocore#1.40.1";
        let line = PlacesLine {
            elsewhere: vec![
                gone(boto, "127.0.0.1:9000", "etl.py:7 load < etl.py:20 main"),
                gone(boto, "127.0.0.1:9000", "etl.py:7 load < etl.py:21 main"),
                gone("duckdb/", "", "q.py:3 <module>"),
                gone("", "s3.amazonaws.com", ""),
            ],
            ..Default::default()
        };
        // (a file read twice says nothing new)
        v.add(Line::Places(line.clone()));
        v.add(Line::Places(line));
        assert!(v.processes.is_empty() && !v.is_empty());
        let said = elsewhere(&v, &[]);
        let en: Vec<_> = said.iter().map(|g| g.said.en()).collect();
        assert_eq!(en.len(), 3, "{en:?}");
        assert!(en[0].starts_with("boto3 at etl.py:7 load sent S3 requests to 127.0.0.1:9000"));
        assert!(
            en[1].starts_with("DuckDB at q.py:3 <module> reads s3:// paths"),
            "{}",
            en[1]
        );
        assert!(
            en[2].starts_with("S3 requests went to s3.amazonaws.com"),
            "{}",
            en[2]
        );
        assert!(said[0].how.en().contains("endpoint_url"));
        // its requests came after all: it is pointed at sonde
        let mut r = reqlog::Record::default();
        r.lists_mut().request_headers.push(reqlog::Header::new(
            "User-Agent",
            "duckdb/v1.4.0(linux_amd64)",
        ));
        assert_eq!(elsewhere(&v, &[r]).len(), 2);
        // handed on, neither the store nor the line is named
        v.rename(&|_| "place-1".into());
        let shut = serde_json::to_string(&elsewhere(&v, &[])).unwrap();
        assert!(!shut.contains("etl.py") && !shut.contains("9000"), "{shut}");
        assert!(shut.contains("boto3"), "{shut}");
    }

    /// 34.7.0's review: every client's way, twelve lines, for a program
    /// that names one: its own, and where the others' are.
    #[test]
    fn the_programs_own_way_is_said_and_the_others_are_pointed_to() {
        assert_eq!(first("s5cmd ls s3://b"), "s5cmd");
        assert_eq!(first("docker run amazon/aws-cli s3 ls"), "container");
        assert_eq!(first("/usr/bin/python3.12 job.py"), "boto3");
        let s5 = no_requests(&["s5cmd".into(), "ls".into()]);
        assert_eq!(s5.ways.len(), 1);
        // in English from the locale, its client in a column of its own
        let text = s5.en();
        assert!(text.contains("\n  s5cmd               reads S3_ENDPOINT_URL"));
        assert!(text.contains("docs/recording.md"), "{text}");
        assert!(text.starts_with("Nothing reached sonde"));
        assert!(text.ends_with("came from a store sonde was not in front of."));
        // a program that names none: no table, where they are
        let none = no_requests(&["./job".into()]);
        assert!(none.ways.is_empty() && none.more.is_none());
        assert!(none.en().contains("docs/recording.md"), "{}", none.en());
        assert!(no_requests_demo().en().starts_with("Nothing reached sonde"));
    }
}
