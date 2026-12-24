// tools/accuracy/known.py's questions that a Node.js program is asked: it
// prints what is true of it, and scripts/accuracy.py holds sonde to it.
//
//     node known.mjs NAME
import { execSync } from "node:child_process";
import { GetObjectCommand, PutObjectCommand, S3Client } from "@aws-sdk/client-s3";

const s3 = new S3Client({ forcePathStyle: true });
const Bucket = "demo";
const truth = {};
await s3.send(new PutObjectCommand({ Bucket, Key: "known/a", Body: "x".repeat(1000) }));

async function fetch() {
  const r = await s3.send(new GetObjectCommand({ Bucket, Key: "known/a" }));
  return r.Body.transformToString();
}

async function orders() {
  for (let i = 0; i < 30; i++) await fetch();
}

async function users() {
  for (let i = 0; i < 10; i++) await fetch();
}

function crunch() {
  const until = performance.now() + 700;
  let n = 0;
  while (performance.now() < until) n = (n * 31 + 7) % 1000003;
  return n;
}

function child() {
  execSync("node -e 'setTimeout(() => {}, 500)'", { env: { PATH: process.env.PATH } });
}

function timed(state, f) {
  const began = performance.now();
  f();
  truth[state] = performance.now() - began;
}

if (process.argv[2] === "who-sent-it") {
  await orders();
  await users();
  Object.assign(truth, { orders: 30, users: 10 });
} else {
  timed("computing", crunch);
  timed("children", child);
}
console.log(JSON.stringify(truth));
