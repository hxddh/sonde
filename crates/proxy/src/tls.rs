//! TLS on the local endpoint, for SDKs that will not speak plain HTTP.
//!
//! The first run makes a certificate authority of its own, issues one
//! certificate for `localhost`, `*.localhost`, `127.0.0.1` and `::1` with
//! it, and forgets the authority's key: nothing else can ever be issued in
//! its name, so trusting it trusts this endpoint alone. The certificate's
//! key is kept (0600) in the folder it was made in, and made again when the
//! certificate is near its end.
//!
//! The program is given a bundle to trust: the machine's own roots and the
//! authority, so that what it reaches besides sonde is trusted as before.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};

/// A certificate's life, in days: under the 825 some platforms allow a
/// server's certificate, and made again once this old.
const LIFE_DAYS: i64 = 800;
const RENEW_DAYS: u64 = 760;

/// Held while one process checks, makes and reads the folder's files, so
/// two never mix one's key with the other's certificate; one older than
/// [`LOCK_STALE`] (its process died) is taken.
const LOCK: &str = "make.lock";
const LOCK_STALE: std::time::Duration = std::time::Duration::from_secs(30);

/// The endpoint's certificate, ready to serve.
pub struct Tls {
    pub config: Arc<rustls::ServerConfig>,
    /// The authority to trust, alone (NODE_EXTRA_CA_CERTS adds it).
    pub ca: PathBuf,
    /// The machine's roots, the authorities the person's own bundles name
    /// ([`OWN_BUNDLES`]) and sonde's (for variables that replace the roots:
    /// AWS_CA_BUNDLE, SSL_CERT_FILE, REQUESTS_CA_BUNDLE).
    pub bundle: PathBuf,
    /// The person set NODE_EXTRA_CA_CERTS: it names the bundle, which holds
    /// theirs, rather than sonde's authority alone.
    node_extra: bool,
}

/// What a program is told to trust instead of the machine's roots, or as
/// well as them: a corporate proxy's root set in one of these without
/// SSL_CERT_FILE was replaced by `--tls` until 41.0:
/// the bundle holds what each names (41.0).
const OWN_BUNDLES: &[&str] = &[
    "AWS_CA_BUNDLE",
    "REQUESTS_CA_BUNDLE",
    "CURL_CA_BUNDLE",
    NODE_EXTRA,
];
const NODE_EXTRA: &str = "NODE_EXTRA_CA_CERTS";

impl Tls {
    /// The certificate kept in `dir`, made there first if it is missing or
    /// near its end.
    pub fn load_or_make(dir: &Path) -> Result<Tls, String> {
        create_private_dir(dir)?;
        let _lock = Lock::take(dir)?;
        let (ca, cert, key) = (
            dir.join("ca.pem"),
            dir.join("cert.pem"),
            dir.join("key.pem"),
        );
        let fresh = std::fs::metadata(&cert)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age.as_secs() < RENEW_DAYS * 86_400);
        // (one made before it named its authority's key is made again)
        let names_authority = std::fs::read(&cert).is_ok_and(|pem| names_its_authority(&pem));
        if !(fresh && names_authority && ca.is_file() && key.is_file()) {
            make(dir)?;
        }
        let chain: Vec<CertificateDer<'static>> = [&cert, &ca]
            .iter()
            .map(|p| CertificateDer::from_pem_file(p).map_err(|e| format!("{}: {e}", p.display())))
            .collect::<Result<_, _>>()?;
        let private =
            PrivateKeyDer::from_pem_file(&key).map_err(|e| format!("{}: {e}", key.display()))?;
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let mut config = rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|e| e.to_string())?
            .with_no_client_auth()
            .with_single_cert(chain, private)
            .map_err(|e| e.to_string())?;
        // HTTP/1.1 only: the proxy serves no other
        config.alpn_protocols = vec![b"http/1.1".to_vec()];
        let own = |k: &str| std::env::var_os(k);
        let bundle = write_bundle(&ca, dir, &own)?;
        Ok(Tls {
            config: Arc::new(config),
            ca,
            bundle,
            node_extra: own(NODE_EXTRA).is_some(),
        })
    }

    /// Variables that make a program trust the endpoint.
    pub fn env(&self) -> Vec<(String, String)> {
        let bundle = self.bundle.to_string_lossy().into_owned();
        let ca = if self.node_extra {
            bundle.clone()
        } else {
            self.ca.to_string_lossy().into_owned()
        };
        [
            ("AWS_CA_BUNDLE", &bundle),
            ("SSL_CERT_FILE", &bundle),
            ("REQUESTS_CA_BUNDLE", &bundle),
            ("CURL_CA_BUNDLE", &bundle),
            ("NODE_EXTRA_CA_CERTS", &ca),
        ]
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
    }
}

/// The folder's [`LOCK`], removed when dropped if it is still this one's
/// (another may have taken it over as stale): it holds a token of its own.
struct Lock(PathBuf, String);

impl Lock {
    fn take(dir: &Path) -> Result<Lock, String> {
        let path = dir.join(LOCK);
        let since = std::time::Instant::now();
        let token = format!("{}-{:016x}", std::process::id(), rand::random::<u64>());
        loop {
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
            {
                Ok(mut f) => {
                    use std::io::Write;
                    if let Err(e) = f.write_all(token.as_bytes()) {
                        let _ = std::fs::remove_file(&path);
                        return Err(format!("{}: {e}", path.display()));
                    }
                    return Ok(Lock(path, token));
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    // (a time in the future, a clock moved: waited out too)
                    let old = std::fs::metadata(&path)
                        .and_then(|m| m.modified())
                        .ok()
                        .and_then(|t| t.elapsed().ok())
                        .is_some_and(|age| age > LOCK_STALE);
                    if old || since.elapsed() > LOCK_STALE {
                        let _ = std::fs::remove_file(&path);
                    } else {
                        std::thread::sleep(std::time::Duration::from_millis(50));
                    }
                }
                // (Windows: a lock another just let go of is still being
                // deleted, and opening it anew is denied for that moment)
                Err(e)
                    if cfg!(windows)
                        && e.kind() == std::io::ErrorKind::PermissionDenied
                        && since.elapsed() <= LOCK_STALE =>
                {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                Err(e) => return Err(format!("{}: {e}", path.display())),
            }
        }
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        if std::fs::read_to_string(&self.0).is_ok_and(|t| t == self.1) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
}

/// A new authority, the endpoint's certificate issued by it, and its key.
/// The authority's key is never written.
fn make(dir: &Path) -> Result<(), String> {
    use rcgen::{
        BasicConstraints, CertificateParams, CertifiedIssuer, DnType, ExtendedKeyUsagePurpose,
        IsCa, KeyPair, KeyUsagePurpose,
    };
    let err = |e: rcgen::Error| e.to_string();
    use chrono::Datelike;
    let day = |d: chrono::DateTime<chrono::Utc>| {
        rcgen::date_time_ymd(d.year(), d.month() as u8, d.day() as u8)
    };
    let now = chrono::Utc::now();
    let (since, until) = (
        day(now - chrono::Duration::days(1)),
        day(now + chrono::Duration::days(LIFE_DAYS)),
    );

    let ca_key = KeyPair::generate().map_err(err)?;
    let mut ca = CertificateParams::new(Vec::<String>::new()).map_err(err)?;
    ca.distinguished_name
        .push(DnType::CommonName, "sonde local endpoint");
    ca.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
    ca.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    (ca.not_before, ca.not_after) = (since, until);
    let ca = CertifiedIssuer::self_signed(ca, ca_key).map_err(err)?;

    let key = KeyPair::generate().map_err(err)?;
    let mut leaf = CertificateParams::new(vec![
        "localhost".to_string(),
        "*.localhost".to_string(),
        "127.0.0.1".to_string(),
        "::1".to_string(),
    ])
    .map_err(err)?;
    leaf.distinguished_name
        .push(DnType::CommonName, "localhost");
    leaf.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    leaf.key_usages = vec![KeyUsagePurpose::DigitalSignature];
    // which key signed it: a strict verifier (Python 3.13's default) refuses a
    // certificate that does not say
    leaf.use_authority_key_identifier_extension = true;
    (leaf.not_before, leaf.not_after) = (since, until);
    let cert = leaf.signed_by(&key, &ca).map_err(err)?;

    write_file(&dir.join("key.pem"), key.serialize_pem().as_bytes(), true)?;
    write_file(&dir.join("ca.pem"), ca.pem().as_bytes(), false)?;
    // the certificate last: its time is what says the three are fresh
    write_file(&dir.join("cert.pem"), cert.pem().as_bytes(), false)
}

/// Whether a certificate (PEM) has the extension that names the key that
/// signed it (the authority key identifier, 2.5.29.35).
fn names_its_authority(pem: &[u8]) -> bool {
    const AKI: &[u8] = &[0x06, 0x03, 0x55, 0x1d, 0x23];
    CertificateDer::from_pem_slice(pem).is_ok_and(|der| der.windows(AKI.len()).any(|w| w == AKI))
}

/// The machine's roots (as far as they can be read), the certificates of
/// the bundles the person's own variables name (`own`: [`OWN_BUNDLES`])
/// and the authority, written only when that changed (a program may be
/// reading it).
fn write_bundle(
    ca: &Path,
    dir: &Path,
    own: &dyn Fn(&str) -> Option<std::ffi::OsString>,
) -> Result<PathBuf, String> {
    use base64::Engine;
    let mut text = String::new();
    // in one order, each once: macOS's keychains hand them out in an order
    // of their own each time, and the bundle is rewritten only when it changes
    let mut roots: Vec<Vec<u8>> = rustls_native_certs::load_native_certs()
        .certs
        .into_iter()
        .map(|c| c.as_ref().to_vec())
        .collect();
    for var in OWN_BUNDLES {
        // (a bundle of ours, a run within a run: what it holds is here already)
        let Some(path) = own(var).filter(|p| !is_bundle(dir, Path::new(p))) else {
            continue;
        };
        if let Ok(pem) = std::fs::read(&path) {
            roots.extend(
                CertificateDer::pem_slice_iter(&pem)
                    .flatten()
                    .map(|c| c.as_ref().to_vec()),
            );
        }
    }
    roots.sort_unstable();
    roots.dedup();
    for c in roots {
        let b64 = base64::engine::general_purpose::STANDARD.encode(&c);
        text.push_str("-----BEGIN CERTIFICATE-----\n");
        for line in b64.as_bytes().chunks(64) {
            text.push_str(std::str::from_utf8(line).unwrap_or_default());
            text.push('\n');
        }
        text.push_str("-----END CERTIFICATE-----\n");
    }
    text.push_str(&std::fs::read_to_string(ca).map_err(|e| format!("{}: {e}", ca.display()))?);
    // named by what it holds: runs at once with bundles of their own each
    // keep theirs, never rewritten under a program that reads it (41 review)
    let hash = text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    let bundle = dir.join(format!("bundle-{hash:016x}.pem"));
    if std::fs::read(&bundle).is_ok_and(|b| b == text.as_bytes()) {
        // (in use: not one a later run clears away)
        let _ = std::fs::File::options()
            .append(true)
            .open(&bundle)
            .and_then(|f| f.set_modified(std::time::SystemTime::now()));
    } else {
        write_file(&bundle, text.as_bytes(), false)?;
    }
    // the bundles no run used for a week (and 40.0's `bundle.pem`) go
    let week = std::time::Duration::from_secs(7 * 24 * 3600);
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        let old = e
            .metadata()
            .and_then(|m| m.modified())
            .is_ok_and(|t| t.elapsed().is_ok_and(|age| age > week));
        if p != bundle && is_bundle(dir, &p) && (old || p.ends_with("bundle.pem")) {
            let _ = std::fs::remove_file(p);
        }
    }
    Ok(bundle)
}

/// Whether `p` is a bundle [`write_bundle`] wrote in `dir`.
fn is_bundle(dir: &Path, p: &Path) -> bool {
    p.parent() == Some(dir)
        && p.file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with("bundle"))
}

fn create_private_dir(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
    }
    Ok(())
}

/// Writes a file whole, through a new file of its own (named by the
/// process and a count) renamed over it: two runs at once never read half
/// of one; a private one is the owner's alone.
fn write_file(path: &Path, bytes: &[u8], private: bool) -> Result<(), String> {
    static COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let wrong = |e: std::io::Error| format!("{}: {e}", path.display());
    let n = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let tmp = path.with_file_name(format!(".{name}.{}.{n}.tmp", std::process::id()));
    let mut open = std::fs::OpenOptions::new();
    open.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        open.mode(if private { 0o600 } else { 0o644 });
    }
    #[cfg(not(unix))]
    let _ = private;
    let mut f = open.open(&tmp).map_err(wrong)?;
    f.write_all(bytes).map_err(wrong)?;
    drop(f);
    std::fs::rename(&tmp, path).map_err(wrong)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A lock taken over as stale is the new holder's: the old holder,
    /// done at last, leaves it be.
    #[test]
    fn a_lock_taken_over_is_not_removed_by_its_old_holder() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(LOCK);
        let old = Lock::take(dir.path()).unwrap();
        let hour_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(hour_ago)
            .unwrap();
        let new = Lock::take(dir.path()).unwrap();
        drop(old);
        assert!(path.exists(), "the new holder's lock is gone");
        drop(new);
        assert!(!path.exists());
    }

    #[test]
    fn made_once_kept_private_and_bundled_with_the_machines_roots() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path().join("tls");
        let t = Tls::load_or_make(&at).unwrap();
        let cert = std::fs::read(at.join("cert.pem")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&at.join("key.pem")), 0o600);
            assert_eq!(mode(&at), 0o700);
        }
        // the authority's key is nowhere
        let names: Vec<String> = std::fs::read_dir(&at)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names.len(), 4, "{names:?}");
        let bundle = std::fs::read_to_string(&t.bundle).unwrap();
        assert!(bundle.ends_with(&std::fs::read_to_string(&t.ca).unwrap()));
        // it names its authority's key (strict verifiers refuse it otherwise)
        assert!(names_its_authority(&cert));
        // made again only when it is old
        Tls::load_or_make(&at).unwrap();
        assert_eq!(std::fs::read(at.join("cert.pem")).unwrap(), cert);
        let env = t.env();
        // (the bundle when this machine sets one of its own)
        let bundle = t.bundle.to_string_lossy();
        let node = if std::env::var_os(NODE_EXTRA).is_some() {
            bundle.clone()
        } else {
            t.ca.to_string_lossy()
        };
        assert!(
            env.iter()
                .any(|(k, v)| k == "NODE_EXTRA_CA_CERTS" && *v == node)
        );
        assert!(
            env.iter()
                .any(|(k, v)| k == "AWS_CA_BUNDLE" && *v == bundle)
        );
    }

    /// A corporate root the person trusts through AWS_CA_BUNDLE (or
    /// REQUESTS_CA_BUNDLE, NODE_EXTRA_CA_CERTS) without SSL_CERT_FILE was
    /// dropped by `--tls`: the program could reach the endpoint and none of
    /// its other hosts. The bundle holds it (41.0).
    #[test]
    fn the_bundle_keeps_the_roots_the_persons_own_bundles_name() {
        let dir = tempfile::tempdir().unwrap();
        let theirs = Tls::load_or_make(&dir.path().join("corporate")).unwrap();
        let corporate = std::fs::read(&theirs.ca).unwrap();
        let ours = Tls::load_or_make(&dir.path().join("tls")).unwrap();
        let der = |pem: &[u8]| {
            CertificateDer::from_pem_slice(pem)
                .unwrap()
                .as_ref()
                .to_vec()
        };
        let held = |b: &Path| -> Vec<Vec<u8>> {
            CertificateDer::pem_slice_iter(&std::fs::read(b).unwrap())
                .map(|c| c.unwrap().as_ref().to_vec())
                .collect()
        };
        for var in ["AWS_CA_BUNDLE", "REQUESTS_CA_BUNDLE", "NODE_EXTRA_CA_CERTS"] {
            let own = |k: &str| (k == var).then(|| theirs.ca.clone().into_os_string());
            let bundle = write_bundle(&ours.ca, ours.ca.parent().unwrap(), &own).unwrap();
            let certs = held(&bundle);
            assert!(certs.contains(&der(&corporate)), "{var}");
            assert!(
                certs.contains(&der(&std::fs::read(&ours.ca).unwrap())),
                "{var}"
            );
        }
        // none set: sonde's authority and the machine's, not theirs
        let plain = write_bundle(&ours.ca, ours.ca.parent().unwrap(), &|_| None).unwrap();
        assert!(!held(&plain).contains(&der(&corporate)));
        // each its own file: one run's never rewritten under another's
        let own = |k: &str| (k == "AWS_CA_BUNDLE").then(|| theirs.ca.clone().into_os_string());
        let with = write_bundle(&ours.ca, ours.ca.parent().unwrap(), &own).unwrap();
        assert_ne!(plain, with);
        assert!(held(&with).contains(&der(&corporate)));
        assert!(!held(&plain).contains(&der(&corporate)));
        // NODE_EXTRA_CA_CERTS set: it names the bundle, theirs within
        let node = Tls {
            node_extra: true,
            ..Tls::load_or_make(&dir.path().join("tls")).unwrap()
        };
        assert!(
            node.env()
                .iter()
                .any(|(k, v)| k == "NODE_EXTRA_CA_CERTS" && *v == node.bundle.to_string_lossy())
        );
    }

    #[test]
    fn made_by_one_at_a_time_and_the_bundle_left_alone_when_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path().join("tls");
        // many at once on a fresh folder: each serves a key and certificate
        // that go together, and all the same ones
        let made: Vec<Vec<u8>> = std::thread::scope(|s| {
            let all: Vec<_> = (0..8)
                .map(|_| {
                    s.spawn(|| {
                        let t = Tls::load_or_make(&at).unwrap();
                        std::fs::read(t.ca).unwrap()
                    })
                })
                .collect();
            all.into_iter().map(|h| h.join().unwrap()).collect()
        });
        assert!(made.windows(2).all(|w| w[0] == w[1]), "one authority");
        let names = || {
            let mut n: Vec<String> = std::fs::read_dir(&at)
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .map(|n| {
                    if n.starts_with("bundle-") {
                        "bundle".into()
                    } else {
                        n
                    }
                })
                .collect();
            n.sort();
            n.dedup();
            n
        };
        assert_eq!(names(), ["bundle", "ca.pem", "cert.pem", "key.pem"]);
        // the bundle is written only when it changes
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let t = Tls::load_or_make(&at).unwrap();
            let ino = || std::fs::metadata(&t.bundle).unwrap().ino();
            let before = ino();
            assert_eq!(Tls::load_or_make(&at).unwrap().bundle, t.bundle);
            assert_eq!(ino(), before);
        }
        // a lock left by a process that died is taken once it is old
        let lock = at.join(LOCK);
        let f = std::fs::File::create(&lock).unwrap();
        f.set_modified(std::time::SystemTime::now() - 2 * LOCK_STALE)
            .unwrap();
        drop(f);
        std::fs::remove_file(at.join("cert.pem")).unwrap();
        Tls::load_or_make(&at).unwrap();
        assert_eq!(names(), ["bundle", "ca.pem", "cert.pem", "key.pem"]);
    }
}
