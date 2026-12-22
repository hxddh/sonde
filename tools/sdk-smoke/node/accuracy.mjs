// The cases of tools/accuracy, as a JavaScript program does them: node accuracy.mjs NAME PREFIX
import { S3Client, PutObjectCommand, GetObjectCommand, HeadObjectCommand, DeleteObjectCommand, DeleteObjectsCommand } from "@aws-sdk/client-s3";

const Bucket = "demo";
const s3 = new S3Client();
const once = new S3Client({ maxAttempts: 1 });
const ROWS = [1, 2, 3, 4];
const put = (Key, v, more = {}, c = s3) => c.send(new PutObjectCommand({ Bucket, Key, Body: Buffer.isBuffer(v) ? v : JSON.stringify(v), ...more }));
const get = async (Key, more = {}) => {
  const r = await s3.send(new GetObjectCommand({ Bucket, Key, ...more }));
  return { text: await r.Body.transformToString(), etag: r.ETag };
};
const load = async (k, or) => {
  try {
    const r = await get(k);
    return [JSON.parse(r.text), r.etag];
  } catch (e) {
    if (e.name !== "NoSuchKey") throw e;
    return [or, null];
  }
};
const on = (etag) => (etag ? { IfMatch: etag } : { IfNoneMatch: "*" });
const status = (e) => e.$metadata?.httpStatusCode;
const range = (n) => [...Array(n).keys()];
const BIG = Buffer.alloc(70 * 1024, "x");

const cases = {
  async "config-read-each-time"(t) {
    await put(t + "conf.json", { a: 1 });
    for (const _ of range(40)) await get(t + "conf.json");
  },
  async "config-watched-with-its-etag"(t) {
    const { ETag } = await put(t + "conf.json", { a: 1 });
    for (const _ of range(40)) await get(t + "conf.json", { IfNoneMatch: ETag }).catch((e) => { if (status(e) !== 304) throw e; });
  },
  async "a-head-before-every-get"(t) {
    await Promise.all(range(20).map((n) => put(`${t}in/${n}.json`, { n })));
    for (const n of range(20)) {
      await s3.send(new HeadObjectCommand({ Bucket, Key: `${t}in/${n}.json` }));
      await get(`${t}in/${n}.json`);
    }
  },
  async "sizes-asked-and-a-few-read"(t) {
    await Promise.all(range(40).map((n) => put(`${t}in/${n}.json`, { n })));
    for (const n of range(40)) {
      await s3.send(new HeadObjectCommand({ Bucket, Key: `${t}in/${n}.json` }));
      if (n % 10 === 0) await get(`${t}in/${n}.json`);
    }
  },
  async "one-object-a-record"(t) {
    for (const n of range(120)) await put(`${t}events/${n}.json`, { n, text: "x".repeat(200) });
  },
  async "records-in-one-file"(t) {
    await put(t + "events.jsonl", Buffer.from(range(120).map((n) => JSON.stringify({ n, text: "x".repeat(200) })).join("\n")));
  },
  async "deletes-one-at-a-time"(t) {
    await Promise.all(range(40).map((n) => put(`${t}tmp/${n}`, BIG)));
    for (const n of range(40)) await s3.send(new DeleteObjectCommand({ Bucket, Key: `${t}tmp/${n}` }));
  },
  async "deletes-in-one-request"(t) {
    await Promise.all(range(40).map((n) => put(`${t}tmp/${n}`, BIG)));
    await s3.send(new DeleteObjectsCommand({ Bucket, Delete: { Objects: range(40).map((n) => ({ Key: `${t}tmp/${n}` })) } }));
  },
  async "a-counter-written-back-blind"(t) {
    for (const _ of range(6)) await put(t + "count.json", (await load(t + "count.json", 0))[0] + 1);
  },
  async "a-counter-written-back-on-its-etag"(t) {
    for (const _ of range(6)) {
      const [v, etag] = await load(t + "count.json", 0);
      await put(t + "count.json", v + 1, on(etag));
    }
  },
  async "job-keeps-a-total-and-a-state-apart"(t) {
    const [done] = await load(t + "state.json", []);
    for (const n of ROWS.filter((n) => !done.includes(n))) {
      await put(`${t}out/${n}.json`, { n });
      await put(t + "total.json", (await load(t + "total.json", 0))[0] + n);
      done.push(n);
      await put(t + "state.json", done);
    }
  },
  async "job-keeps-the-total-with-what-it-counts"(t) {
    for (const n of ROWS) {
      await put(`${t}out/${n}.json`, { n });
      for (;;) {
        const [s, etag] = await load(t + "state.json", { done: [], total: 0 });
        if (s.done.includes(n)) break;
        try {
          await put(t + "state.json", { done: [...s.done, n].sort(), total: s.total + n }, on(etag));
          break;
        } catch (e) {
          if (status(e) !== 412 && status(e) !== 409) throw e;
        }
      }
    }
  },
  async "job-marks-a-row-done-before-it-is"(t) {
    for (const n of ROWS) {
      try {
        await put(`${t}done/${n}`, 1, { IfNoneMatch: "*" });
      } catch (e) {
        if (status(e) !== 412) throw e;
        continue;
      }
      await put(`${t}out/${n}.json`, { n });
    }
  },
  async "job-names-its-outputs-by-their-input"(t) {
    for (const n of ROWS) await put(`${t}out/part-${n}.json`, { n, square: n * n });
  },
  async "errors-swallowed"(t) {
    for (const n of ROWS) await put(`${t}out/${n}.json`, { n }, {}, once).catch((e) => console.log("skipped", n, e.name));
  },
  async "errors-left-to-the-sdk"(t) {
    for (const n of ROWS) await put(`${t}out/${n}.json`, { n });
  },
};
await cases[process.argv[2]](process.argv[3]);
