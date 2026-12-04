use super::*;

/// Most requests each on a connection of its own (`obs.connections`).
pub(super) fn connections(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    let records = ctx.records;
    let total = ctx.total;
    // most requests each on a connection of its own: a client made for each
    // (`boto3.client` in a loop), which connects to the store again each
    // time. A run recorded before 34.6.0 marks none: no finding.
    let opened = opened_alone(records);
    if records.len() >= ctx.at(MANY_CONNECTIONS, 2) && opened.len() * 5 > records.len() * 4 {
        let n = opened.len();
        // an SDK's client made again, or a command started for each request
        let key = if sent_by_sdk(records) {
            "obs.connections"
        } else {
            "obs.connections.cli"
        };
        out.push(
            info(
                p(
                    key,
                    &[("n", n.to_string()), ("total", records.len().to_string())],
                ),
                ctx.of_records(&mut opened.iter().copied()),
            )
            .weigh(n, 0, total),
        );
    }
}
