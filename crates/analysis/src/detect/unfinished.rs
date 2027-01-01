use super::*;

/// Uploads in parts never completed (`obs.unfinished`).
pub(super) fn unfinished(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    let total = ctx.total;
    let unfinished =
        ctx.of_episodes(&|e| e.shape == Shape::Multipart && e.title().ends_with("(not completed)"));
    if !unfinished.is_empty() {
        let n = unfinished.len();
        let impact = ctx.requests_of(&unfinished);
        // (a log's, from when: a release that forgot to complete them)
        let began = |r: &&Record| r.kind == "CreateMultipartUpload";
        let since = match super::when::of_a_log(ctx.records) {
            true => {
                let times: Vec<i64> = (unfinished.iter())
                    .flat_map(|i| &ctx.episodes[*i].records)
                    .filter_map(|id| ctx.by_id.get(id))
                    .filter(began)
                    .map(crate::profile::start_us)
                    .collect();
                let all: Vec<i64> = (ctx.records.iter())
                    .filter(began)
                    .map(crate::profile::start_us)
                    .collect();
                super::when::began(&times, &all)
            }
            false => None,
        };
        let mut o = warn(
            p("obs.unfinished", &[("n", n.to_string()), ("s", plural(n))]),
            unfinished,
        )
        .weigh(impact, 0, total);
        super::when::say_began(&mut o, since);
        out.push(o);
    }
}

/// Files of a format no commit of the run took (`obs.orphans`), and those
/// written again under other names before one.
pub(super) fn orphans(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    let mut of = ctx.of_episodes(&|e| e.title_says("loose.uncommitted"));
    let again = ctx.of_episodes(&|e| e.title_says("loose.again"));
    let said = |key, n: usize| p(key, &[("n", n.to_string()), ("s", plural(n))]);
    let mut phrases = Vec::new();
    if !of.is_empty() {
        phrases.push(said("obs.orphans", of.len()));
    }
    if !again.is_empty() {
        let key = match of.is_empty() {
            true => "obs.orphans.again",
            false => "obs.orphans.also",
        };
        phrases.push(said(key, again.len()));
    }
    if phrases.is_empty() {
        return;
    }
    of.extend(again);
    of.sort_unstable();
    let impact = ctx.requests_of(&of);
    let mut found = warn(phrases[0].clone(), of);
    found.text = crate::phrase::en(&phrases);
    found.phrases = phrases;
    out.push(found.weigh(impact, 0, ctx.total));
}
