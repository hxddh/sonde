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
        return;
    }
    // … or one line's requests alone, among those of a program that keeps
    // its client everywhere else: the line that opens the most (48.0)
    let least = ctx.at(MANY_CONNECTIONS, 2);
    if opened.len() * 5 <= least * 4 || !sent_by_sdk(records) {
        return;
    }
    let opened: HashSet<u64> = opened.into_iter().collect();
    // (every line of the way that led to it: one that sends through a helper
    // makes its client there, while the helper's own line sends the others' too)
    // (read again of each record, not kept: a million ways are 13 MiB)
    let mut lines: HashMap<String, (usize, usize, usize)> = HashMap::new();
    for r in records {
        for (depth, line) in sonde_proxy::callers::path(r).into_iter().enumerate() {
            let n = lines.entry(line).or_default();
            n.0 += usize::from(opened.contains(&r.id));
            n.1 += 1;
            n.2 = n.2.max(depth);
        }
    }
    let worst = lines
        .into_iter()
        .filter(|(_, (n, all, _))| *all >= least && n * 5 > all * 4)
        .max_by_key(|(line, (n, _, depth))| (*n, std::cmp::Reverse((*depth, line.clone()))));
    if let Some((line, (n, all, _))) = worst {
        let mut ids = records
            .iter()
            .filter(|r| opened.contains(&r.id))
            .filter(|r| sonde_proxy::callers::path(r).contains(&line))
            .map(|r| r.id);
        out.push(
            info(
                p(
                    "obs.connections.line",
                    &[
                        ("n", n.to_string()),
                        ("total", all.to_string()),
                        ("line", line.to_string()),
                    ],
                ),
                ctx.of_records(&mut ids),
            )
            .weigh(n, 0, total),
        );
    }
}
