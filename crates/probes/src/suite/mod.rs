//! The probes, by category.

pub mod checksums;
pub mod conditional;
pub mod consistency;
pub mod framing;
pub mod listing;
pub mod misc;
pub mod multipart;
pub mod range;
pub mod refusals;

use crate::Probe;
use crate::model::{Category, Judgement, Needs, ProbeMeta, Steps, Verdict};
use crate::phrase::{Phrase, ph};

/// `Error` when a step the probe only prepares with (`labels`: the object
/// it then tests on) did not succeed: the probe could not run, which is
/// neither a pass nor a broken guarantee. `None` when they all did, or
/// when a step says "not implemented" (the judge says unsupported then).
pub(crate) fn setup_failed(s: &Steps, labels: &[&str]) -> Option<Judgement> {
    if s.any_not_implemented().is_some() {
        return None;
    }
    let failed = labels.iter().map(|l| s.at(l)).find(|x| !x.ok())?;
    Some(Judgement::say(
        Verdict::Error,
        ph!("judge.setup.failed", p1 = failed.describe()),
        s,
    ))
}

/// `Error` when a write that is itself the test (`labels`) was not let
/// through: no answer at all, or 403 AccessDenied (a bucket that may not be
/// written). That says nothing of the feature, where a 400 or a 501 does.
pub(crate) fn write_refused(s: &Steps, labels: &[&str]) -> Option<Judgement> {
    // a step that never ran was not refused
    let failed = labels.iter().filter_map(|l| s.get(l)).find(|x| {
        x.status.is_none()
            || (x.is(403)
                && matches!(
                    x.code.as_deref(),
                    Some("AccessDenied" | "AllAccessDisabled" | "InvalidAccessKeyId")
                ))
    })?;
    Some(Judgement::say(
        Verdict::Error,
        ph!("judge.setup.refused", p1 = failed.describe()),
        s,
    ))
}

/// A probe's catalog entry: its words are `core.probe.<id>.title`,
/// `.description` and `.aws` of the app's locale files.
pub(crate) fn meta(id: &str, category: Category, needs: &[Needs]) -> ProbeMeta {
    let text = |part: &str| vec![Phrase::new(format!("probe.{id}.{part}"), &[])];
    let (title_text, description_text, aws_behavior_text) =
        (text("title"), text("description"), text("aws"));
    ProbeMeta {
        id: id.into(),
        category,
        title: crate::phrase::en(&title_text),
        description: crate::phrase::en(&description_text),
        aws_behavior: crate::phrase::en(&aws_behavior_text),
        title_text,
        description_text,
        aws_behavior_text,
        needs: needs.to_vec(),
    }
}

/// Every probe, in display order.
pub fn all() -> Vec<Box<dyn Probe>> {
    let mut v: Vec<Box<dyn Probe>> = Vec::new();
    v.extend(conditional::probes());
    v.extend(consistency::probes());
    v.extend(checksums::probes());
    v.extend(framing::probes());
    v.extend(multipart::probes());
    v.extend(range::probes());
    v.extend(listing::probes());
    v.extend(misc::probes());
    v.extend(refusals::probes());
    v
}
