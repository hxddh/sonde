//! What a trial of a recorded run would try, said before it runs: its
//! command and folder, the scenarios (the project's own when its
//! `sonde.toml` names some, else those chosen from what the run did), and
//! whether every run would write to the same place ([`place`]: what `sonde
//! run --trial` and the app both refuse a trial for, unless told to run it
//! there). The app plans a trial of a run it shows with it.

use std::path::Path;

use crate::run::RunFile;
use sonde_proxy::fault::Scenario;

/// A trial of a run, planned.
#[derive(Debug)]
pub struct Plan {
    /// The run's command, as typed: what each run of the trial runs
    /// ([`crate::typed`]: its file may hide values in it).
    pub command: String,
    /// The folder it ran in.
    pub cwd: Option<String>,
    pub scenarios: Vec<Scenario>,
    /// The scenarios are the project's own (`[[scenario]]` in its `sonde.toml`).
    pub project: bool,
    /// Where the trial's runs would write ([`place`]).
    pub place: Place,
    /// The run writes and nothing gives each run a place of its own
    /// ([`Place::Shared`]): a trial writes where the clean run wrote.
    pub shares_place: bool,
    /// What the project says of its data (`[data]` in its `sonde.toml`).
    pub rules: crate::data::Rules,
}

/// Where the runs of a trial write, as far as the clean run and its
/// command say: known before any run under a fault.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// The clean run wrote nothing: there is nothing to write over.
    Reads,
    /// The command says each run's place ([`names_its_place`]).
    Named,
    /// The command says none, and every write of the clean run was to a
    /// place with its run's name (`clean`) in it: the program reads
    /// `SONDE_TRIAL`, or the word is chance (a folder `clean/`): said, and a
    /// run under a fault writes where it writes (37.0: held to the places
    /// with its own name, each other write refused, so a program writing
    /// under `clean/` broke under every fault).
    Seen,
    /// Neither: every run under a fault would write where the clean run
    /// wrote. Tried all the same, warned (D-580).
    Shared,
}

/// The name of a trial's clean run: `{trial}` and `SONDE_TRIAL` in it.
pub const CLEAN: &str = "clean";

/// Where a trial of `command` would write, from what its clean run did
/// ([`Place`]). A write is a PUT, POST or DELETE, whatever its answer.
pub fn place(command: &str, clean: &[reqlog::Record]) -> Place {
    let mut writes = clean
        .iter()
        .filter(|r| matches!(r.method.as_str(), "PUT" | "POST" | "DELETE"))
        .peekable();
    if writes.peek().is_none() {
        return Place::Reads;
    }
    if names_its_place(command) {
        return Place::Named;
    }
    let held = sonde_proxy::Made::default();
    held.keep_to(Some(CLEAN));
    let named = writes.all(|r| {
        held.strays(
            &r.method,
            &r.kind,
            r.bucket.as_deref(),
            r.key.as_deref(),
            r.rare().request_body.as_deref(),
        )
        .is_none()
    });
    if named { Place::Seen } else { Place::Shared }
}

/// Whether a command gives each run of a trial a place of its own, as far
/// as its words say: `{trial}` in it, or SONDE_TRIAL named.
pub fn names_its_place(command: &str) -> bool {
    command.contains("{trial}") || command.contains("SONDE_TRIAL")
}

/// The scenarios a project names: the `[[scenario]]` tables of the
/// `sonde.toml` found from `dir` upwards (to the repository's root), read as
/// `sonde run --trial` reads them ([`crate::project`]). None when there is no
/// such file.
pub fn project_scenarios(dir: &Path) -> Result<Vec<Scenario>, String> {
    Ok(crate::project::of(dir)?
        .map(|p| p.scenarios)
        .unwrap_or_default())
}

/// The plan of a trial of the run `s`, its command as typed when it was
/// recorded into the runs folder `runs` here ([`crate::typed::to_run`]);
/// refused for a trial itself, a run of no command, one from elsewhere whose
/// command hides a value, and a run that sent no requests.
pub fn of(s: &RunFile, runs: &Path) -> Result<Plan, String> {
    if s.header.scenario.is_some() {
        return Err("this run is a trial itself: try the run it is a trial of".into());
    }
    s.header
        .command
        .as_deref()
        .filter(|c| crate::program::program_key(Some(c)).is_some())
        .ok_or("only a run of a command can be tried under faults")?;
    let command = crate::typed::to_run(runs, &s.header)
        .map_err(|why| format!("no trial: {why}"))?
        .ok_or("only a run of a command can be tried under faults")?;
    if s.records.is_empty() {
        return Err("no trial: the run sent no requests to fail".into());
    }
    let cwd = s.header.cwd.clone();
    // (a folder on another machine, or none here, names no scenarios)
    let (project, rules) = match cwd
        .as_deref()
        .and_then(|d| crate::code::local_dir(Path::new(d)))
    {
        Some(d) => crate::project::of(&d)?
            .map(|p| (p.scenarios, p.file.data))
            .unwrap_or_default(),
        None => Default::default(),
    };
    let own = !project.is_empty();
    let place = place(&command, &s.records);
    Ok(Plan {
        place,
        shares_place: place == Place::Shared,
        command,
        cwd,
        scenarios: if own {
            project
        } else {
            crate::trial::choose(&s.records, &s.header.url)
        },
        project: own,
        rules,
    })
}

impl Plan {
    /// What of the run's data a trial tries, of `names` (none: what it tries
    /// by default), and the faults among them. `demo`: on sonde's own store.
    pub fn data(
        &self,
        names: &[String],
        clean: &RunFile,
        demo: bool,
    ) -> Result<(crate::data_trial::Plan, Vec<Scenario>), String> {
        let own: &[Scenario] = if self.project { &self.scenarios } else { &[] };
        let mut asked = crate::data_trial::Asked::default();
        let mut faults = Vec::new();
        for n in names {
            if !asked.named(n, own)? {
                faults.push(n.clone());
            }
        }
        let words: Vec<String> = self
            .command
            .split_whitespace()
            .map(str::to_string)
            .collect();
        let data = crate::data_trial::plan(
            &asked,
            faults.is_empty(),
            &self.rules,
            &words,
            &clean.records,
            clean.header.program_ms.unwrap_or_default(),
            self.place,
            demo,
        )
        .map_err(|_| {
            format!(
                "{}: {}",
                crate::data_trial::NoPlace::WHAT,
                crate::data_trial::NoPlace::HOW
            )
        })?;
        let faults = if data.alone {
            Vec::new()
        } else {
            let faults = self.named(&faults)?;
            // (another's write into a store that is not one to try things on)
            let stores = faults
                .iter()
                .find(|s| s.rules.iter().any(|r| r.effect.stores()));
            if let Some(s) = stores.filter(|_| !demo && !here(&clean.header.url)) {
                return Err(format!(
                    "{}: sonde stores objects again itself in this trial, so it runs on --demo or a store on this machine alone",
                    s.name
                ));
            }
            faults
        };
        Ok((data, faults))
    }

    /// The scenarios asked for by name, from the plan's and the built-in
    /// ones (`slowdown:3`: pressed harder, see
    /// [`sonde_proxy::fault::scenario_asked`]); all of the plan's when none is
    /// named.
    pub fn named(&self, names: &[String]) -> Result<Vec<Scenario>, String> {
        if names.is_empty() {
            return Ok(self.scenarios.clone());
        }
        names
            .iter()
            .map(|n| {
                if let Some(s) = self.scenarios.iter().find(|s| &s.name == n) {
                    return Ok(s.clone());
                }
                // a project's own scenario of the name says its times itself
                let name = n.split_once(':').map_or(n.as_str(), |(name, _)| name);
                if self.project && self.scenarios.iter().any(|s| s.name == name) {
                    return Err(format!(
                        "{n}: {name} is the project's own scenario (sonde.toml says its times)"
                    ));
                }
                sonde_proxy::fault::scenario_asked(n)?
                    .ok_or_else(|| format!("{n}: no such scenario"))
            })
            .collect()
    }
}

/// Whether a store's address is this machine's own.
fn here(url: &str) -> bool {
    let host = url.split_once("://").map_or(url, |(_, rest)| rest);
    let host = host.split(['/', '?']).next().unwrap_or("");
    let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
    let host = match host.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or(""),
        None => host.split(':').next().unwrap_or(""),
    };
    host == "localhost"
        || host.ends_with(".localhost")
        || (host.parse::<std::net::IpAddr>()).is_ok_and(|ip| ip.is_loopback())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::run::RunHeader;

    /// A runs folder that keeps no command as typed.
    const NO_RUNS: &str = "/nonexistent/sonde/runs";

    fn run(command: &str, cwd: Option<&Path>) -> RunFile {
        let rec = |id: u64, method: &str, op: &str| reqlog::Record {
            id,
            time: chrono::Utc::now(),
            method: method.into(),
            kind: op.into(),
            bucket: Some("b".into()),
            key: Some(format!("k{id}").into()),
            status: Some(200),
            ..Default::default()
        };
        let mut header = RunHeader::new("ep", "http://s3", "", Some(command.into()));
        if let Some(d) = cwd {
            header = header.ran_in(d);
        }
        RunFile {
            header,
            records: vec![rec(1, "PUT", "PutObject"), rec(2, "GET", "GetObject")],
            logs: Vec::new(),
            vitals: Default::default(),
            afresh: false,
        }
    }

    #[test]
    fn a_plan_is_the_scenarios_chosen_from_what_the_run_did() {
        let s = run("python job.py --out s3://b/x", None);
        let plan = of(&s, Path::new(NO_RUNS)).unwrap();
        let chosen: Vec<String> = crate::trial::choose(&s.records, &s.header.url)
            .into_iter()
            .map(|x| x.name)
            .collect();
        let names: Vec<String> = plan.scenarios.iter().map(|x| x.name.clone()).collect();
        assert_eq!(names, chosen);
        assert!(names.contains(&"lost-answer".to_string()), "{names:?}");
        assert!(!plan.project);
        assert_eq!(plan.command, "python job.py --out s3://b/x");
        assert!(
            plan.shares_place,
            "no {{trial}}: every run writes one place"
        );
        // by name: of the plan's or built in; an unknown one is refused
        assert_eq!(plan.named(&["error".into()]).unwrap().len(), 1);
        assert_eq!(plan.named(&[]).unwrap().len(), names.len());
        assert!(plan.named(&["nope".into()]).is_err());
        // pressed harder: the two that fail a request's first attempt, by a count
        let hard = plan.named(&["slowdown:3".into(), "error".into()]).unwrap();
        assert_eq!(
            (hard[0].name.as_str(), hard[0].rules[0].times),
            ("slowdown", 3)
        );
        assert_eq!(
            hard[0].about,
            "503 SlowDown on each distinct request's first 3 attempts"
        );
        assert_eq!(hard[1].rules[0].times, 1);
        for (spec, says) in [
            ("slowdown:0", "from 1 to 5"),
            ("slowdown:9", "from 1 to 5"),
            ("slowdown:x", "from 1 to 5"),
            ("cut-body:2", "only slowdown and error"),
            ("nope:2", "no such scenario"),
        ] {
            let e = plan.named(&[spec.into()]).unwrap_err();
            assert!(e.contains(says), "{spec}: {e}");
        }
    }

    #[test]
    fn a_stale_listing_is_chosen_off_aws_and_tried_on_aws_when_named() {
        // a program that lists what it wrote
        let mut s = run("python job.py", None);
        let mut list = s.records[1].clone();
        list.id = 3;
        list.method = "GET".into();
        list.kind = "ListObjectsV2".into();
        list.key = None;
        s.records.push(list);
        let names = |plan: &Plan| -> Vec<String> {
            plan.scenarios.iter().map(|x| x.name.clone()).collect()
        };
        s.header.url = "http://127.0.0.1:9000".into();
        assert!(names(&of(&s, Path::new(NO_RUNS)).unwrap()).contains(&"stale-list".into()));
        // AWS S3 lists every write that finished: never by default there
        s.header.url = "https://s3.us-east-1.amazonaws.com".into();
        let plan = of(&s, Path::new(NO_RUNS)).unwrap();
        assert!(
            !names(&plan).contains(&"stale-list".into()),
            "{:?}",
            names(&plan)
        );
        // and still tried when asked by name (`--trial=stale-list`)
        let named = plan.named(&["stale-list".into()]).unwrap();
        assert_eq!(named[0].name, "stale-list");
    }

    #[test]
    fn a_trial_a_run_of_no_command_and_a_run_of_no_requests_are_not_tried() {
        let mut t = run("python job.py", None);
        t.header.scenario = Some("slowdown".into());
        assert!(
            of(&t, Path::new(NO_RUNS))
                .unwrap_err()
                .contains("a trial itself")
        );
        let mut none = run("python job.py", None);
        none.header.command = None;
        assert!(
            of(&none, Path::new(NO_RUNS))
                .unwrap_err()
                .contains("only a run of a command")
        );
        let mut quiet = run("python job.py", None);
        quiet.records.clear();
        assert!(
            of(&quiet, Path::new(NO_RUNS))
                .unwrap_err()
                .contains("no requests to fail")
        );
    }

    #[test]
    fn a_command_with_a_place_of_its_own_per_run_does_not_share_it() {
        for command in [
            "python job.py --out s3://b/{trial}/",
            "sh -c 'python job.py --out s3://b/$SONDE_TRIAL/'",
        ] {
            let plan = of(&run(command, None), Path::new(NO_RUNS)).unwrap();
            assert!(!plan.shares_place, "{command}");
            assert_eq!(plan.place, Place::Named);
            // kept as written, to run it again
            assert_eq!(plan.command, command);
        }
    }

    /// A command whose file hides `{trial}` in a value is tried as typed
    /// when recorded here (its place its own), and not at all from elsewhere.
    #[test]
    fn a_trial_runs_the_command_as_typed_never_one_with_a_hidden_value() {
        let typed = "OUT=s3://b/{trial}/ python job.py --api-key k1";
        let dir = tempfile::tempdir().unwrap();
        let s = run(&crate::program::scrub_command(typed), None);
        let kept = s.header.command.clone().unwrap();
        assert!(!names_its_place(&kept), "{kept}");
        let e = of(&s, dir.path()).unwrap_err();
        assert!(e.contains("values hidden"), "{e}");
        crate::typed::keep(dir.path(), &s.header, typed, &dir.path().join("r.sonde")).unwrap();
        let plan = of(&s, dir.path()).unwrap();
        assert_eq!(plan.command, typed);
        assert_eq!(
            plan.place,
            Place::Named,
            "{{trial}} read where it was typed"
        );
    }

    #[test]
    fn where_a_trial_would_write_is_read_from_the_clean_runs_writes() {
        let at = |method: &str, op: &str, key: Option<&str>| reqlog::Record {
            method: method.into(),
            kind: op.into(),
            bucket: Some("b".into()),
            key: key.map(Into::into),
            status: Some(200),
            ..Default::default()
        };
        let put = |key: &str| at("PUT", "PutObject", Some(key));
        let get = at("GET", "GetObject", Some("in/rows"));
        // it reads only: nothing to write over
        assert_eq!(
            place("python job.py", std::slice::from_ref(&get)),
            Place::Reads
        );
        // it writes, and says nothing of where: every run in one place
        let shared = [get.clone(), put("out/state")];
        assert_eq!(place("python job.py", &shared), Place::Shared);
        assert_eq!(place("python job.py {trial}", &shared), Place::Named);
        // SONDE_TRIAL read by the program: every write names its run
        let seen = [get.clone(), put("etl-clean/state"), put("etl-clean/out/1")];
        assert_eq!(place("python job.py", &seen), Place::Seen);
        // one write elsewhere, a refused one too, and it is shared
        let mut stray = seen.to_vec();
        let mut refused = put("state");
        refused.status = Some(403);
        stray.push(refused);
        assert_eq!(place("python job.py", &stray), Place::Shared);
        // `clean` as part of a word names no run
        let word = [put("cleaned/state")];
        assert_eq!(place("python job.py", &word), Place::Shared);
        // a batch of deletes goes by each of its keys
        let batch = |keys: &[&str]| {
            let mut r = at("POST", "DeleteObjects", None);
            let objects: String = keys
                .iter()
                .map(|k| format!("<Object><Key>{k}</Key></Object>"))
                .collect();
            r.rare_mut().request_body = Some(format!("<Delete>{objects}</Delete>"));
            r
        };
        let own = [put("etl-clean/a"), batch(&["etl-clean/a"])];
        assert_eq!(place("python job.py", &own), Place::Seen);
        let others = [put("etl-clean/a"), batch(&["etl-clean/a", "etl/b"])];
        assert_eq!(place("python job.py", &others), Place::Shared);
    }

    #[test]
    fn a_projects_own_scenarios_are_the_plan_when_its_sonde_toml_names_some() {
        let project = tempfile::tempdir().unwrap();
        let sub = project.path().join("etl");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::create_dir_all(project.path().join(".git")).unwrap();
        std::fs::write(
            project.path().join("sonde.toml"),
            "[check]\nmax-requests = 10\n\n[[scenario]]\nname = \"flaky-puts\"\nfault = \"503 SlowDown\"\non = [\"PutObject\"]\nprefix = \"out/\"\ntimes = 2\n\n[[scenario]]\nname = \"lag\"\nfault = \"delay 200ms\"\n",
        )
        .unwrap();
        // found from the folder the command ran in, upwards
        let found = project_scenarios(&sub).unwrap();
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].name, "flaky-puts");
        assert_eq!(found[0].about, "503 SlowDown on PutObject under out/");
        assert_eq!(found[0].rules[0].times, 2);
        assert_eq!(found[1].rules[0].times, 0, "a delay meets every attempt");
        let plan = of(&run("python job.py", Some(&sub)), Path::new(NO_RUNS)).unwrap();
        assert!(plan.project);
        let names: Vec<_> = plan.scenarios.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["flaky-puts", "lag"]);
        // (its own times are sonde.toml's: not asked for here)
        assert!(
            plan.named(&["flaky-puts:3".into()])
                .unwrap_err()
                .contains("the project's own")
        );
        // a built-in one can still be asked for by name
        assert_eq!(
            plan.named(&["flaky-puts".into(), "error".into()])
                .unwrap()
                .len(),
            2
        );
        // what the command line refuses is refused here: one reading
        for (toml, says) in [
            (
                "[[scenario]]\nname = \"clean\"\nfault = \"500\"\n",
                "run without faults",
            ),
            (
                "[[scenario]]\nname = \"slow\"\nfault = \"500\"\n",
                "one of sonde's own",
            ),
            ("[program]\nname = \"\"\n", "an empty name"),
            (
                "[[scenario]]\nname = \"bad name\"\nfault = \"500\"\n",
                "a name is letters, digits",
            ),
            (
                "[[scenario]]\nname = \"x\"\nfault = \"500\"\nwhen = 1\n",
                "unknown field `when`",
            ),
        ] {
            std::fs::write(project.path().join("sonde.toml"), toml).unwrap();
            let e = project_scenarios(&sub).unwrap_err();
            assert!(e.contains(says), "{e}");
        }
        // and no file above the repository's root is read
        let outside = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(outside.path().join("repo/.git")).unwrap();
        std::fs::write(outside.path().join("sonde.toml"), "[[scenario]]\n").unwrap();
        assert!(
            project_scenarios(&outside.path().join("repo"))
                .unwrap()
                .is_empty()
        );
    }
}
