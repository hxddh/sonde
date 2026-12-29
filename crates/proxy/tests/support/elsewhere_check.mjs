// Run by callers.rs's test with sonde's hook in NODE_OPTIONS: signed S3
// requests to a store that is not sonde (nothing there), over node:http and
// fetch, and one to sonde's own address.
import http from "node:http";

const headers = { authorization: "AWS4-HMAC-SHA256 Credential=k/20260101/us-east-1/s3/aws4_request, Signature=0", "user-agent": "MinIO (linux; x64) minio-js/8.0.0" };

function own(port) {
  return new Promise((done) => http.get({ host: "127.0.0.1", port, path: "/b/k", headers }).on("error", (e) => done(e.code)));
}
console.log(await own(9));
console.log(await own(9));
console.log(await own(11));
await fetch("http://127.0.0.1:3/b/k", { headers: { ...headers, "user-agent": "aws-sdk-js/3.900.0" } }).catch(() => console.log("fetch"));
