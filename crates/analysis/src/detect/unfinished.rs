use super::*;

/// Uploads in parts never completed (`obs.unfinished`).
pub(super) fn unfinished(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    let total = ctx.total;
    let unfinished =
        ctx.of_episodes(&|e| e.shape == Shape::Multipart && e.title().ends_with("(not completed)"));
    if !unfinished.is_empty() {
        let n = unfinished.len();
        let impact = ctx.requests_of(&unfinished);
        out.push(
            warn(
                p("obs.unfinished", &[("n", n.to_string()), ("s", plural(n))]),
                unfinished,
            )
            .weigh(impact, 0, total),
        );
    }
}

/// Files of a format written with no commit after them (`obs.orphans`).
pub(super) fn orphans(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    let total = ctx.total;
    let orphans = ctx.of_episodes(&|e| e.title_says("loose.uncommitted"));
    if !orphans.is_empty() {
        let n = orphans.len();
        let impact = ctx.requests_of(&orphans);
        out.push(
            warn(
                p("obs.orphans", &[("n", n.to_string()), ("s", plural(n))]),
                orphans,
            )
            .weigh(impact, 0, total),
        );
    }
}
