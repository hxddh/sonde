//! Fixes in a Python data library's own words. A program that writes with
//! pandas or deltalake never calls an S3 client: boto3's code is no change
//! it can make. Which library its line called is in the run
//! ([`sonde_proxy::callers::package`]); what to write in its place is here.
//!
//! Each was run against the program it is a fix of, and sends the fewer
//! requests it says (`tools/accuracy/mended.py`): a library no change here was
//! run for gets the finding's words, and no code.

use reqlog::Record;

use crate::fixes::Fix;

/// Python packages that send a program's own S3 calls as it wrote them: an
/// SDK's code is a fix there.
const SDKS: &[&str] = &[
    "boto3",
    "botocore",
    "aioboto3",
    "aiobotocore",
    "s3transfer",
    "minio",
    "requests",
    "urllib3",
    "httpx",
    "aiohttp",
    "smart_open",
];

/// The libraries known by name here: their names say nothing of whose
/// program it is.
pub(crate) const KNOWN: &[&str] = &[
    "dask",
    "datasets",
    "deltalake",
    "duckdb",
    "fsspec",
    "lance",
    "lancedb",
    "pandas",
    "polars",
    "pyarrow",
    "pyiceberg",
    "s3fs",
    "torch",
    "xarray",
    "zarr",
];

/// The library most of `rs` were sent by, as the line of the program that
/// sent them called it; none for an SDK, or where the run does not say. A
/// request that names no line (a call shorter than the look at the program)
/// speaks for no other library: a tenth that do are enough (Arrow's are sent
/// from threads of its own, and a busy machine looks at fewer of them), as
/// the finding's line is said of the same ones.
/// Of those, a look between two calls of the line names the line and no library: a
/// tenth that name one are enough again (48.0: one look in nine, and Arrow's own
/// change went unsaid in one run of twenty).
pub fn library<'a>(rs: &[&'a Record]) -> Option<&'a str> {
    let mut n: Vec<(&str, usize)> = Vec::new();
    for p in rs.iter().filter_map(|r| sonde_proxy::callers::package(r)) {
        match n.iter_mut().find(|(q, _)| *q == p) {
            Some(e) => e.1 += 1,
            None => n.push((p, 1)),
        }
    }
    let looked = (rs.iter().filter(|r| sonde_proxy::callers::looked(r))).count();
    let named: usize = n.iter().map(|e| e.1).sum();
    n.into_iter()
        .max_by_key(|e| e.1)
        .filter(|(p, k)| {
            k * 2 >= named && k * 10 >= looked && looked * 10 >= rs.len() && !SDKS.contains(p)
        })
        .map(|(p, _)| p)
}

/// The change that acts on a finding of kind `key` for a program that
/// calls `library`; `at` is the table or folder it is about, as a URI.
pub fn fix_for(key: &str, library: &str, at: &str) -> Option<Fix> {
    let code = match (key, library) {
        ("obs.commits", "deltalake") => format!(
            "# one commit for the rows at hand, not one each\nimport pyarrow as pa\nfrom deltalake import DeltaTable, write_deltalake\nwrite_deltalake(\"{at}\", pa.concat_tables(batches), mode=\"append\")\n# rows that arrive apart: compact what they left, and keep the log short\ndt = DeltaTable(\"{at}\")\ndt.optimize.compact()\ndt.create_checkpoint()"
        ),
        ("obs.commits", "pyiceberg") => "# one commit for the rows at hand, not one each\nimport pyarrow as pa\ntable.append(pa.concat_tables(batches))".into(),
        ("obs.commits", "lance") => format!(
            "# one version for the rows at hand, not one each\nimport lance\nimport pyarrow as pa\nlance.write_dataset(pa.concat_tables(batches), \"{at}\", mode=\"append\")\n# rows that arrive apart: compact what they left\nlance.dataset(\"{at}\").optimize.compact_files()"
        ),
        ("obs.relog", "deltalake") => format!(
            "# open the table once and pass it on: it reads only the commits since\nfrom deltalake import DeltaTable, write_deltalake\ndt = DeltaTable(\"{at}\")\nfor batch in batches:\n    write_deltalake(dt, batch, mode=\"append\")  # dt, not its address\ndt.update_incremental()  # before a read, for what others committed"
        ),
        ("obs.relog", "lance") => format!(
            "# open the dataset once and keep it\nimport lance\nds = lance.dataset(\"{at}\")\nfor rows in wanted:\n    ds.take(rows)\nds = lance.write_dataset(batch, ds, mode=\"append\")  # ds, not its address"
        ),
        ("obs.small", "pandas") => format!(
            "# one file for the frames at hand, not one each\nimport pandas as pd\npd.concat(frames).to_parquet(\"{at}/all.parquet\")"
        ),
        ("obs.small", "polars") => format!(
            "# one file for the frames at hand, not one each\nimport polars as pl\npl.concat(frames).write_parquet(\"{at}/all.parquet\")"
        ),
        ("obs.small" | "obs.hot.many", "zarr") => "# larger chunks: an object each, sized to what one read asks for\nimport zarr\na = zarr.create_array(store, shape=shape, chunks=(1000, 1000), dtype=\"f4\")\n# or read a block once and index it in memory\nblock = a[start:stop]".into(),
        ("obs.small.parts", "pandas" | "pyarrow" | "pyiceberg") => "# one PUT for a small file: the upload in parts starts only once it is large\nimport pyarrow.fs as fs\ns3 = fs.S3FileSystem(allow_delayed_open=True)\npq.write_table(table, \"bucket/key.parquet\", filesystem=s3)  # pandas: df.to_parquet(..., filesystem=s3)".into(),
        ("obs.listed", "pyarrow") => "# find the dataset's files once, and filter that one\nimport pyarrow.dataset as ds\ndataset = ds.dataset(path, filesystem=s3, format=\"parquet\", partitioning=\"hive\")  # before the loop\nfor day in days:\n    dataset.to_table(filter=ds.field(\"day\") == day)".into(),
        ("obs.serial.reads", "polars") => format!(
            "# one scan of the folder: its files are read at once, not one after another\nimport polars as pl\ndf = pl.scan_parquet(\"{at}/*.parquet\").collect()"
        ),
        ("obs.serial.reads", "pandas") => format!(
            "# the folder, not each file: they are read at once, not one after another\nimport pandas as pd\ndf = pd.read_parquet(\"{at}/\")"
        ),
        ("obs.serial.reads", "s3fs") => format!(
            "# every path in one call: they are read at once, not one after another\nimport s3fs\nfs = s3fs.S3FileSystem()\nbodies = fs.cat(fs.ls(\"{at}/\"))  # path: bytes"
        ),
        ("obs.headget", "s3fs" | "fsspec" | "zarr") => "# one GET an object of a few MB: no exists() before it, and no HEAD for its size\nimport s3fs\nfs = s3fs.S3FileSystem(max_concurrency=1)  # zarr: FsspecStore.from_url(url, storage_options={\"max_concurrency\": 1})\ntry:\n    data = fs.cat_file(path)\nexcept FileNotFoundError:\n    data = None".into(),
        _ => return None,
    };
    Some(Fix {
        sdk: "config",
        code: code.into(),
        setting: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Forty requests of threads of a library's own: `looks` name the
    /// program's line, the first `named` of them the library too.
    fn sent(looks: usize, named: usize) -> Vec<Record> {
        let by = sonde_proxy::callers::LOOKED;
        (0..40)
            .map(|i| {
                let mut r = Record {
                    id: i as u64 + 1,
                    kind: "ListObjectsV2".into(),
                    ..Default::default()
                };
                if i < looks {
                    let said = match i < named {
                        true => format!("{by} pyarrow"),
                        false => by.to_string(),
                    };
                    let h = reqlog::Header::new(sonde_proxy::callers::CALLER_BY_HEADER, said);
                    r.lists_mut().request_headers.push(h);
                }
                r
            })
            .collect()
    }

    #[test]
    fn the_looks_that_name_the_line_say_whose_call_it_is() {
        let of = |looks, named| {
            let rs = sent(looks, named);
            library(&rs.iter().collect::<Vec<_>>()).map(String::from)
        };
        assert_eq!(of(20, 12).as_deref(), Some("pyarrow"));
        assert_eq!(of(9, 1).as_deref(), Some("pyarrow"));
        // too few looks, or too few of them inside it
        assert_eq!((of(3, 3), of(20, 1), of(9, 0)), (None, None, None));
    }
}
