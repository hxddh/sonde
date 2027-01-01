#!/usr/bin/env python3
"""Twelve made-up days of production S3 logs, and two days before (docs/accuracy.md, 56.0's): fixed seeds, no network.

    python gen.py DIR

What is true of each is in truth.json, as DIR/truth.json has it again.
"""
import json, math, os, random, re, sys, uuid
from datetime import datetime, timezone
from urllib.parse import quote
HERE = sys.argv[1]
ACCT = "123456789012"
OWNER = "79a59df900b949e55d96a1e698fbacedfd6e09d98eacf8f8d5218e7cd47ef2be"
KB, MB = 1024, 1024 * 1024
AL = "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789"
B64 = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"

def ts(s): return datetime.fromisoformat(s).replace(tzinfo=timezone.utc).timestamp()
def dt(t): return datetime.fromtimestamp(t, timezone.utc)
def iso(t): return dt(t).strftime("%Y-%m-%dT%H:%M:%SZ")
def ymd(t, sep="/"): return dt(t).strftime(f"%Y{sep}%m{sep}%d")
def hod(t): return (t % 86400) / 3600
def szof(key, med, sig=0.7): return max(60, int(med * math.exp(random.Random(key).gauss(0, sig))))

UA = {
 "boto": "Boto3/1.35.36 md/Botocore#1.35.36 ua/2.0 os/linux#6.1.109-118.189.amzn2023.x86_64 md/arch#x86_64 lang/python#3.12.6 md/pyimpl#CPython cfg/retry-mode#standard Botocore/1.35.36",
 "boto_lambda": "Boto3/1.34.145 md/Botocore#1.34.145 ua/2.0 os/linux#5.10.227-239.884.amzn2.x86_64 md/arch#x86_64 lang/python#3.11.10 md/pyimpl#CPython exec-env/AWS_Lambda_python3.11 cfg/retry-mode#legacy Botocore/1.34.145",
 "java": "aws-sdk-java/2.28.16 Linux/5.10.226-214.880.amzn2.x86_64 OpenJDK_64-Bit_Server_VM/17.0.12+7-LTS Java/17.0.12 vendor/Amazon.com_Inc. io/sync http/Apache cfg/retry-mode/legacy",
 "go": "aws-sdk-go-v2/1.32.2 ua/2.1 os/linux lang/go#1.23.2 md/GOOS#linux md/GOARCH#arm64 api/s3#1.65.3",
 "js": "aws-sdk-js/3.670.0 ua/2.1 os/linux#6.1.112-122.189.amzn2023.aarch64 lang/js md/nodejs#20.18.0 api/s3#3.670.0",
 "js_lambda": "aws-sdk-js/3.667.0 ua/2.1 os/linux#5.10.226-235.879.amzn2.x86_64 lang/js md/nodejs#20.17.0 api/s3#3.667.0 exec-env/AWS_Lambda_nodejs20.x",
 "spark": "Hadoop 3.3.6-amzn-5, aws-sdk-java/1.12.772 Linux/6.1.109-118.189.amzn2023.x86_64 OpenJDK_64-Bit_Server_VM/17.0.12+7-LTS java/17.0.12 scala/2.12.18 vendor/Amazon.com_Inc. cfg/retry-mode/standard",
 "cli": "aws-cli/2.18.5 md/awscrt#0.22.0 ua/2.0 os/linux#6.1.109-118.189.amzn2023.x86_64 md/arch#x86_64 lang/python#3.12.6 md/pyimpl#CPython cfg/retry-mode#standard md/installer#exe md/prompt#off md/command#s3.sync",
 "console": "S3Console/0.4, aws-internal/3 aws-sdk-java/1.12.750 Linux/5.10.226-192.879.amzn2int.x86_64 OpenJDK_64-Bit_Server_VM/25.372-b08 java/1.8.0_372 vendor/Oracle_Corporation cfg/retry-mode/standard",
}
# canonical op -> (server access log op, cloudtrail event, sdk method)
OPS = {"GET": ("REST.GET.OBJECT", "GetObject"), "HEAD": ("REST.HEAD.OBJECT", "HeadObject"),
 "PUT": ("REST.PUT.OBJECT", "PutObject"), "DEL": ("REST.DELETE.OBJECT", "DeleteObject"),
 "LIST": ("REST.GET.BUCKET", "ListObjects"), "INIT": ("REST.POST.UPLOADS", "CreateMultipartUpload"),
 "PART": ("REST.PUT.PART", "UploadPart"), "DONE": ("REST.POST.UPLOAD", "CompleteMultipartUpload"),
 "ABORT": ("REST.DELETE.UPLOAD", "AbortMultipartUpload")}
MSG = {"AccessDenied": "Access Denied", "NoSuchKey": "The specified key does not exist.",
 "SlowDown": "Please reduce your request rate.", "InternalError": "We encountered an internal error. Please try again.",
 "ServiceUnavailable": "Service is unable to handle request.",
 "PreconditionFailed": "At least one of the pre-conditions you specified did not hold"}

class Svc:
    def __init__(s, name, role, sess, n, ua, rot=3600, deploys=(), e5=0.0003, miss=0.003, lat=1.0, thr=70, ver="1.0.0"):
        s.__dict__.update(name=name, role=role, sess=sess, n=n, ua=ua, rot=rot, deploys=list(deploys), e5=e5,
                          miss=miss, lat=lat, thr=thr, ver=ver)
        s.cache = {}
    def who(s, t, r):
        """(session, ip, pod) of replica r at time t; changes at deploys and as credentials are renewed."""
        g = sum(t >= d for d in s.deploys)
        rot = s.rot if s.sess in ("boto", "java", "go", "js") else (21600 if s.sess == "lambda" else 10**9)
        ph = random.Random(f"{s.name}/{r}").random() * rot
        k = int((t + ph) // rot)
        c = s.cache.get((g, k, r))
        if c: return c
        R = random.Random(f"{s.name}/{r}/{g}/{k}"); P = random.Random(f"{s.name}/{r}/{g}")
        b = max([k * rot - ph] + [d for d in s.deploys if d <= t])
        hx = lambda q, n: "".join(q.choice("0123456789abcdef") for _ in range(n))
        x = {"boto": lambda: f"botocore-session-{int(b)}", "java": lambda: f"aws-sdk-java-{int(b*1000)+R.randrange(999)}",
             "go": lambda: str(int(b) * 10**9 + R.randrange(10**9)), "js": lambda: f"aws-sdk-js-session-{int(b*1000)+R.randrange(999)}",
             "ec2": lambda: "i-0" + hx(P, 16), "ecs": lambda: hx(P, 32), "lambda": lambda: s.name,
             "eks": lambda: f"eks-prod-{s.name[:12]}-{uuid.UUID(int=P.getrandbits(128))}", "emr": lambda: "i-0" + hx(P, 16),
             "glue": lambda: "GlueJobRunnerSession"}[s.sess]()
        q = R if s.sess == "lambda" else P
        ip = f"10.{q.choice([20,24,28])}.{q.randrange(1,190)}.{q.randrange(4,250)}"
        rs = hx(random.Random(f"{s.name}/rs/{g}"), 10).translate(str.maketrans("aeiou013", "bcdfghjk"))
        pod = f"{s.name}-{rs}-{''.join(P.choice('bcdfghjklmnpqrstvwxz2456789') for _ in range(5))}"
        c = s.cache[(g, k, r)] = (x, ip, pod)
        return c

def day(peak=13, low=.12):
    return lambda h: low + (1 - low) * (0.5 + 0.5 * math.cos(2 * math.pi * (h - peak) / 24)) ** 1.5
def flat(h): return 1.0
def window(a, b): return lambda h: 1.0 if (a <= h < b if a < b else h >= a or h < b) else 0.0

class Log:
    def __init__(L, seed, start, hours):
        L.r = random.Random(seed); L.a = ts(start); L.b = L.a + hours * 3600
        L.ev = []; L.err_rules = []; L.slow_rules = []; L.expire = []
    def poisson(L, lam):
        if lam > 40: return max(0, round(L.r.gauss(lam, math.sqrt(lam))))
        n, p, e = 0, L.r.random(), math.exp(-lam)
        while p > e: n += 1; p *= L.r.random()
        return n
    def times(L, perday, prof, a=None, b=None):
        mean = sum(prof(i / 12) for i in range(288)) / 288
        out, x, t = [], 0.0, L.a if a is None else a
        b = L.b if b is None else b
        while t < b:
            x = .75 * x + L.r.gauss(0, .1)
            w = min(300, b - t)
            lam = perday / 86400 * w * prof(hod(t)) / mean * math.exp(x)
            out += [t + L.r.random() * w for _ in range(L.poisson(lam))]
            t += 300
        return sorted(out)
    def every(L, sec, jit=.03, a=None, b=None):
        t = (L.a if a is None else a) + L.r.random() * sec; b = b or L.b
        while t < b:
            yield t; t += sec * (1 + L.r.uniform(-jit, jit))
    def zipf(L, n, p=2.3): return int(n * L.r.random() ** p)
    def do(L, s, t, op, b, k, size=0, q=None, st=200, err=None, miss=None, rep=None, sent=None, tries=0, who=None):
        r = L.r
        rep = r.randrange(s.n) if rep is None else rep
        e = dict(t=t, s=s, op=op, b=b, k=k, size=size, q=q, st=st, err=err, sent=sent, who=who or s.who(t, rep), rep=rep, attempt=tries)
        if op == "DEL" and st == 200: e["st"] = 204
        if op in ("GET", "HEAD") and not err and r.random() < (s.miss if miss is None else miss):
            d, _, f = k.rpartition("/")
            if miss is None: e["k"] = d + "/" + re.sub(r"\d", lambda m: str(r.randrange(10)), f)
            e["st"], e["err"] = 404, "NoSuchKey"
        if e["st"] < 300:
            for f in L.err_rules:
                x = f(e)
                if x: e["st"], e["err"] = x; break
            else:
                if r.random() < s.e5: e["st"], e["err"] = r.choice([(500, "InternalError"), (503, "SlowDown"), (503, "ServiceUnavailable"), (500, "InternalError")])
        ok = e["st"] < 300
        load = 1 + .08 * day()(hod(t))
        base = {"GET": 21, "HEAD": 11, "PUT": 27, "DEL": 15, "LIST": 48, "INIT": 17, "PART": 33, "DONE": 70, "ABORT": 20}[op]
        turn = base * s.lat * load * math.exp(r.gauss(0, .42))
        if r.random() < .012: turn *= r.uniform(4, 18)
        xfer = 0
        if ok and op in ("GET", "PUT", "PART"):
            xfer = (sent or size) / (s.thr * MB * math.exp(r.gauss(0, .3))) * 1000
        if not ok: turn = (base * .6 if e["st"] < 500 else 12 if e["err"] == "SlowDown" else 190) * math.exp(r.gauss(0, .5))
        f = 1.0
        if ok:
            for g in L.slow_rules: f *= g(e)
        e["turn"] = max(2, turn * f); e["total"] = max(e["turn"] + r.choice([0, 0, 1, 1, 2, 3]), (turn + xfer) * f + r.random() * 2)
        if L.a <= t < L.b: L.ev.append(e)
        if e["st"] >= 500 and tries < 3:
            L.do(s, t + e["total"] / 1000 + r.uniform(.05, .3) * 3 ** tries, op, b, k, size, q, miss=0, rep=rep, sent=sent, tries=tries + 1, who=who)
        return e
    def list_(L, s, t, b, prefix, pages=1, last=None, rep=None, v=True, delim=False):
        rep = L.r.randrange(s.n) if rep is None else rep
        for i in range(pages):
            n = 1000 if i < pages - 1 else (L.r.randint(3, 950) if last is None else last)
            q = "list-type=2&prefix=" + quote(prefix, safe="") + "&max-keys=1000" + ("&delimiter=%2F" if delim else "")
            if i: q += "&continuation-token=" + quote("1" + "".join(L.r.choice(B64) for _ in range(66)) + "==", safe="")
            e = L.do(s, t, "LIST", b, prefix, q=q + "&encoding-type=url", sent=320 + n * L.r.randint(255, 300), rep=rep)
            t += e["total"] / 1000 + .02 + L.r.random() * .08
        return t
    def mpu(L, s, t, b, k, size, part=16 * MB, complete=True, abort=False, par=4, stop=None):
        r = L.r; rep = r.randrange(s.n); w = s.who(t, rep)
        uid = "".join(r.choice(B64[:-2] + "._") for _ in range(96))
        a = L.do(s, t, "INIT", b, k, q="uploads", rep=rep, sent=420, who=w)
        if a["st"] >= 300 and a["st"] < 500: return
        n = math.ceil(size / part); lanes = [t + a["total"] / 1000 + .05] * par
        for i in range(n if stop is None else min(stop, n)):
            j = lanes.index(min(lanes)); sz = part if i < n - 1 else size - part * (n - 1)
            e = L.do(s, lanes[j], "PART", b, k, sz, q=f"partNumber={i+1}&uploadId={uid}", rep=rep, who=w)
            lanes[j] += e["total"] / 1000 + r.random() * .03
        t = max(lanes) + .05
        if complete: L.do(s, t, "DONE", b, k, size, q=f"uploadId={uid}", rep=rep, sent=480, who=w)
        elif abort: L.do(s, t + r.uniform(1, 20), "ABORT", b, k, q=f"uploadId={uid}", st=204, rep=rep, who=w)
    def noise(L, buckets, people=("maria.k", "t.osei"), n=6):
        """a person in the console now and then, and scanners from the internet"""
        for p in people:
            s = Svc("console", "AWSReservedSSO_PowerUserAccess_4f1c9a77be20d3e8", "lambda", 1, "console", miss=0)
            for _ in range(n):
                t = L.a + 3600 * L.r.uniform(.05, .95) * (L.b - L.a) / 3600
                L.list_(s, t, L.r.choice(buckets), "", 1, L.r.randint(4, 40), delim=True)
                L.ev[-1]["who"] = (p, "198.51.100.23", "console")
        s = Svc("anon", None, "lambda", 1, "console")
        for _ in range(n * 2):
            e = L.do(s, L.r.uniform(L.a, L.b), "GET", L.r.choice(buckets), L.r.choice([".env", ".git/config", "index.html", "backup.zip", "robots.txt"]), st=403, err="AccessDenied")
            e["who"] = ("", f"203.0.113.{L.r.randrange(2, 250)}", ""); e["anon"] = True
    def lifecycle(L, b, mk, n, at=.6):
        d = math.floor(L.a / 86400) * 86400
        while d < L.b:
            for _ in range(n):
                t = d + at * 3600 + L.r.expovariate(1 / 900)
                if L.a <= t < L.b: L.expire.append((t, b, mk(t)))
            d += 86400

# ---------- writers ----------
REGION = "eu-west-1"
def rid(r): return "".join(r.choice(AL) for _ in range(16))
def write_access(L, path, region=REGION, disorder=0):
    r, rows = L.r, []
    for e in L.ev:
        s, op, st, err = e["s"], e["op"], e["st"], e["err"]; ok = st < 300
        anon = e.get("anon")
        kk = "-" if op == "LIST" else quote(quote(e["k"], safe="/"), safe="/")
        uri = "/" if op == "LIST" else "/" + quote(e["k"], safe="/")
        q = e["q"]
        if s.ua in ("go", "js", "js_lambda") and not anon and not q:
            q = {"GET": "x-id=GetObject", "PUT": "x-id=PutObject", "DEL": "x-id=DeleteObject"}.get(op)
        if q: uri += "?" + q
        m = {"GET": "GET", "HEAD": "HEAD", "PUT": "PUT", "DEL": "DELETE", "LIST": "GET", "INIT": "POST", "PART": "PUT", "DONE": "POST", "ABORT": "DELETE"}[op]
        sent = size = "-"
        if ok:
            if op == "GET": size = e["size"]; sent = e["sent"] or size
            elif op in ("HEAD", "PUT", "PART"): size = e["size"]
            elif op in ("LIST", "INIT"): sent = e["sent"]
            elif op == "DONE": sent, size = e["sent"], e["size"]
        elif st == 304: size = e["size"]
        elif op != "HEAD": sent = {403: 243, 404: 278, 412: 325, 500: 282, 503: 334}[st] + len(kk) % 37 * (st == 404)
        if e["sent"] and ok and op == "GET": st = 206
        who = "-" if anon else f"arn:aws:sts::{ACCT}:assumed-role/{s.role}/{e['who'][0]}"
        turn = "-" if (not ok and st != 304) or op == "ABORT" else int(e["turn"])
        ua = "Mozilla/5.0 (compatible; CensysInspect/1.1; +https://about.censys.io/)" if anon else UA[s.ua]
        host = "".join(r.choice(B64) for _ in range(75)) + "="
        sig = "- TLS_AES_128_GCM_SHA256 -" if anon else ("SigV4 ECDHE-RSA-AES128-GCM-SHA256 AuthHeader" if s.ua == "spark" else "SigV4 TLS_AES_128_GCM_SHA256 AuthHeader")
        tls = "TLSv1.2" if s.ua == "spark" else "TLSv1.3"
        rows.append((e["t"], f'{OWNER} {e["b"]} [{dt(e["t"]).strftime("%d/%b/%Y:%H:%M:%S +0000")}] {e["who"][1]} {who} {rid(r)} {OPS[op][0]} {kk} "{m} {uri} HTTP/1.1" {st} {err or "-"} {sent} {size} {int(e["total"])} {turn} "-" "{ua}" - {host} {sig} {e["b"]}.s3.{region}.amazonaws.com {tls} - -'))
    for t, b, k in L.expire:
        host = "".join(r.choice(B64) for _ in range(75)) + "="
        rows.append((t, f'{OWNER} {b} [{dt(t).strftime("%d/%b/%Y:%H:%M:%S +0000")}] - AmazonS3 {rid(r)} S3.EXPIRE.OBJECT {quote(quote(k,safe="/"),safe="/")} "-" - - - {r.randrange(900, 90000)} - - "-" "-" - {host} - - - - - - -'))
    rows = [(t + r.random() * disorder, x) for t, x in rows]
    rows.sort(key=lambda x: x[0])
    with open(path, "w") as f: f.writelines(x + "\n" for _, x in rows)
    return len(rows)

def write_trail(L, path, region=REGION):
    r, n = L.r, 0
    L.ev.sort(key=lambda e: e["t"])
    with open(path, "w") as f:
        f.write('{"Records": [\n')
        for e in L.ev:
            if e.get("anon"): continue
            s, op, ok = e["s"], e["op"], e["st"] < 300
            R = random.Random(s.role); rk = "AROA" + "".join(R.choice(AL) for _ in range(17))
            R = random.Random(f"{s.role}{e['who'][0]}")
            p = {"bucketName": e["b"], "Host": f"{e['b']}.s3.{region}.amazonaws.com"}
            if op == "LIST": p.update({"list-type": "2", "prefix": e["k"], "max-keys": "1000", "encoding-type": "url"})
            else: p["key"] = e["k"]
            if op in ("PART", "DONE", "ABORT"): p.update(dict(x.split("=", 1) for x in e["q"].split("&")))
            if op == "INIT": p["uploads"] = ""
            i = e["size"] if ok and op in ("PUT", "PART") else 0
            o = (e["sent"] or e["size"]) if ok and op in ("GET", "LIST", "INIT", "DONE") else 0 if ok or op == "HEAD" else 260
            res = [{"type": "AWS::S3::Object", "ARN": f"arn:aws:s3:::{e['b']}/{e['k']}"}] if op != "LIST" else [{"type": "AWS::S3::Object", "ARNPrefix": f"arn:aws:s3:::{e['b']}/{e['k']}"}]
            res.append({"accountId": ACCT, "type": "AWS::S3::Bucket", "ARN": f"arn:aws:s3:::{e['b']}"})
            d = {"eventVersion": "1.10", "userIdentity": {"type": "AssumedRole", "principalId": f"{rk}:{e['who'][0]}",
                  "arn": f"arn:aws:sts::{ACCT}:assumed-role/{s.role}/{e['who'][0]}", "accountId": ACCT,
                  "accessKeyId": "ASIA" + "".join(R.choice(AL) for _ in range(16)),
                  "sessionContext": {"sessionIssuer": {"type": "Role", "principalId": rk, "arn": f"arn:aws:iam::{ACCT}:role/{s.role}", "accountId": ACCT, "userName": s.role},
                  "attributes": {"creationDate": iso(e["t"] // 3600 * 3600 + R.randrange(-1800, 0)), "mfaAuthenticated": "false"}}},
                 "eventTime": iso(e["t"]), "eventSource": "s3.amazonaws.com", "eventName": OPS[op][1], "awsRegion": region,
                 "sourceIPAddress": e["who"][1], "userAgent": f"[{UA[s.ua]}]"}
            if e["err"]: d["errorCode"], d["errorMessage"] = e["err"], MSG[e["err"]]
            d.update({"requestParameters": p, "responseElements": None,
                 "additionalEventData": {"SignatureVersion": "SigV4", "CipherSuite": "TLS_AES_128_GCM_SHA256", "bytesTransferredIn": i, "AuthenticationMethod": "AuthHeader",
                   "x-amz-id-2": "".join(r.choice(B64) for _ in range(75)) + "=", "bytesTransferredOut": o},
                 "requestID": rid(r), "eventID": str(uuid.UUID(int=r.getrandbits(128), version=4)), "readOnly": op in ("GET", "HEAD", "LIST"),
                 "resources": res, "eventType": "AwsApiCall", "managementEvent": False, "recipientAccountId": ACCT, "eventCategory": "Data",
                 "tlsDetails": {"tlsVersion": "TLSv1.3", "cipherSuite": "TLS_AES_128_GCM_SHA256", "clientProvidedHostHeader": f"{e['b']}.s3.{region}.amazonaws.com"}})
            f.write((",\n" if n else "") + json.dumps(d, separators=(",", ":"))); n += 1
        f.write("\n]}\n")
    return n

def write_otlp(L, path, region=REGION):
    r, groups, n = L.r, {}, 0
    for e in L.ev:
        if not e.get("anon"): groups.setdefault((int(e["t"] // 60), e["s"].name, e["who"][2]), []).append(e)
    av = lambda k, v: {"key": k, "value": {"intValue": str(v)} if isinstance(v, int) else {"stringValue": v}}
    J = lambda o: json.dumps(o, separators=(",", ":"))
    with open(path, "w") as f:
        f.write('{"resourceSpans": [\n'); first = True
        for key in sorted(groups):
            g = sorted(groups[key], key=lambda e: e["t"]); s = g[0]["s"]
            v = s.ver[sum(g[0]["t"] >= d for d in s.deploys)] if isinstance(s.ver, (list, tuple)) else s.ver
            lang = {"go": "go", "java": "java", "boto": "python", "js": "nodejs", "spark": "java"}[s.ua]
            res = {"attributes": [av("service.name", s.name), av("service.version", v), av("deployment.environment.name", "production"), av("k8s.namespace.name", "prod"),
                   av("k8s.pod.name", key[2]), av("cloud.provider", "aws"), av("cloud.region", region), av("telemetry.sdk.language", lang), av("telemetry.sdk.name", "opentelemetry")]}
            scope = {"go": "go.opentelemetry.io/contrib/instrumentation/github.com/aws/aws-sdk-go-v2/otelaws", "java": "io.opentelemetry.aws-sdk-2.2",
                     "python": "opentelemetry.instrumentation.botocore", "nodejs": "@opentelemetry/instrumentation-aws-sdk"}[lang]
            f.write(("" if first else ",\n") + '{"resource":' + J(res) + ',"scopeSpans":[{"scope":' + J({"name": scope, "version": "0.56.0"}) + ',"spans":[\n'); first = False
            out = []
            for e in g:
                m = OPS[e["op"]][1].replace("ListObjects", "ListObjectsV2")
                a = [av("rpc.system", "aws-api"), av("rpc.service", "S3"), av("rpc.method", m), av("aws.s3.bucket", e["b"])]
                a += [av("aws.s3.prefix", e["k"])] if e["op"] == "LIST" else [av("aws.s3.key", e["k"])]
                a += [av("aws.request_id", rid(r)), av("server.address", f"{e['b']}.s3.{region}.amazonaws.com"), av("http.request.method", {"GET": "GET", "HEAD": "HEAD", "PUT": "PUT", "DEL": "DELETE", "LIST": "GET", "PART": "PUT", "ABORT": "DELETE"}.get(e["op"], "POST")),
                      av("http.response.status_code", e["st"])]
                if e["st"] < 300 and e["op"] == "GET": a.append(av("http.response.body.size", e["size"]))
                if e["st"] < 300 and e["op"] in ("PUT", "PART"): a.append(av("http.request.body.size", e["size"]))
                if e["attempt"]: a.append(av("http.request.resend_count", e["attempt"]))
                if e["err"]: a.append(av("error.type", e["err"]))
                t0 = int(e["t"] * 1e9); t1 = t0 + int((e["total"] + 1.5 + r.expovariate(.6)) * 1e6)
                out.append(J({"traceId": "%032x" % r.getrandbits(128), "spanId": "%016x" % r.getrandbits(64), "parentSpanId": "%016x" % r.getrandbits(64),
                    "name": f"S3.{m}", "kind": 3, "startTimeUnixNano": str(t0), "endTimeUnixNano": str(t1), "attributes": a,
                    "status": {"code": 2, "message": MSG[e["err"]]} if e["err"] else {}})); n += 1
            f.write(",\n".join(out) + "\n]}]}")
        f.write("\n]}\n")
    return n

def P(what, who, where, a, b=None, factor=None):
    return {"what": what, "who": who, "where": where, "from": a, "until": b, "factor": factor}
def hx(r, n): return "".join(r.choice("0123456789abcdef") for _ in range(n))

# ---------- the logs ----------
def zl01():
    """shop; one writer refused from 14:37 on, reads of the same role go on"""
    L = Log(5601, "2026-11-10T00:00:00", 24); r = L.r; T = ts("2026-11-10T14:37:12")
    api = Svc("catalog-api", "prod-catalog-api", "go", 9, "go", deploys=[ts("2026-11-10T09:51:00")])
    img = Svc("image-resizer", "prod-image-resizer-lambda", "lambda", 14, "js_lambda")
    exp = Svc("order-exporter", "prod-order-exporter", "ecs", 2, "java")
    inv = Svc("invoice-renderer", "prod-invoice-renderer", "ecs", 3, "boto")
    idx = Svc("search-indexer", "prod-search-indexer", "java", 2, "java")
    shp = Svc("log-shipper", "prod-eks-node", "ec2", 11, "go")
    L.err_rules.append(lambda e: (403, "AccessDenied") if e["s"] is inv and e["op"] == "PUT" and e["t"] >= T else None)
    for t in L.times(8200, day(18, .15)):
        i = L.zipf(42000); k = f"products/{i%97:02d}/{i:06d}.json"; L.do(api, t, "GET", "nw-prod-catalog", k, szof(k, 6 * KB))
    for t in L.times(1700, day(14, .05)):
        i = hx(r, 12); k = f"original/{ymd(t)}/{i}.jpg"; e = L.do(img, t, "GET", "nw-prod-media", k, szof(k, 2.2 * MB, .5)); 
        if e["st"] == 200:
            for w in (200, 640, 1280): L.do(img, t + .3 + w / 2000, "PUT", "nw-prod-media", f"thumb/{w}/{i}.webp", int(w * w * r.uniform(.06, .1)), rep=e["rep"])
    for n, t in enumerate(L.every(70)): L.do(exp, t, "PUT", "nw-prod-orders", f"exports/{ymd(t)}/{dt(t).hour:02d}/orders-{int(t)}.json.gz", int(r.lognormvariate(10.5, .5)))
    for t in L.times(1050, day(17, .12)):
        L.do(inv, t, "GET", "nw-prod-orders", f"templates/invoice-{r.choice(['de','en','fr','nl'])}.html", 18211 + r.randrange(4))
        k = f"invoices/{ymd(t)}/INV-{r.randrange(10**7, 10**8)}.pdf"; z = int(r.lognormvariate(11.3, .3))
        for j in range(3):
            e = L.do(inv, t + .8 + j * r.uniform(28, 35), "PUT", "nw-prod-documents", k, z)
            if e["st"] != 403: break
    for t in L.every(3600):
        t = L.list_(idx, t, "nw-prod-catalog", "products/", 6)
        for _ in range(r.randint(15, 60)):
            i = r.randrange(42000); k = f"products/{i%97:02d}/{i:06d}.json"; t += r.random() * .4; L.do(idx, t, "GET", "nw-prod-catalog", k, szof(k, 6 * KB))
    for t in L.times(3300, day(17, .5)): L.do(shp, t, "PUT", "nw-prod-logs", f"k8s/{ymd(t)}/{dt(t).hour:02d}/{hx(r,16)}.log.gz", int(r.lognormvariate(12, .8)))
    L.noise(["nw-prod-catalog", "nw-prod-media", "nw-prod-documents"]); L.lifecycle("nw-prod-logs", lambda t: f"k8s/2026/10/11/{r.randrange(24):02d}/{hx(r,16)}.log.gz", 260)
    return L, [P("every write of this role is refused (403 AccessDenied); its reads of templates still work", "prod-invoice-renderer", "nw-prod-documents/invoices/", iso(T))]

def zl02():
    """healthy data platform, 2 days: nightly batch with big objects and long times"""
    L = Log(5602, "2026-11-16T00:00:00", 48); r = L.r
    ing = Svc("event-ingest", "ingest-collector", "eks", 8, "go")
    wh = Svc("nightly-warehouse", "EMR_EC2_WarehouseRole", "emr", 16, "spark", thr=45, lat=1.3)
    das = Svc("dashboard-api", "bi-dashboard-api", "java", 4, "java")
    bak = Svc("pg-backup", "rds-export-backup", "ec2", 2, "cli", thr=38)
    ml = Svc("feature-reader", "ml-feature-reader", "boto", 5, "boto")
    for t in L.times(7000, day(19, .2)): L.do(ing, t, "PUT", "orbit-lake", f"raw/events/dt={ymd(t,'-')}/hour={dt(t).hour:02d}/{uuid.UUID(int=r.getrandbits(128))}.json.gz", int(r.lognormvariate(12.2, .6)))
    for d in (0, 1):
        t0 = L.a + d * 86400 + 3600 + r.uniform(0, 400)
        for h in range(24): L.list_(wh, t0 + h * 2, "orbit-lake", f"raw/events/dt={ymd(t0-86400,'-')}/hour={h:02d}/", 1)
        for t in L.times(3300 * 24 / 3.3, flat, t0 + 60, t0 + 60 + 3.3 * 3600):
            if r.random() < .62:
                k = f"warehouse/facts/part-{r.randrange(1800):05d}.snappy.parquet"; z = szof(k, 300 * MB, .3); L.do(wh, t, "GET", "orbit-lake", k, z, sent=int(min(z, r.choice([8, 32, 64, 128]) * MB)) - r.randrange(9))
            elif r.random() < .5: k = f"warehouse/dims/{r.choice(['customer','product','store'])}/part-{r.randrange(40):05d}.parquet"; L.do(wh, t, "HEAD", "orbit-lake", k, szof(k, 40 * MB))
            else: L.do(wh, t, "PUT", "orbit-lake", f"warehouse/daily/dt={ymd(t0-86400,'-')}/part-{r.randrange(3000):05d}-{hx(r,8)}.snappy.parquet", int(r.lognormvariate(17.6, .5)))
        L.do(wh, t0 + 3.4 * 3600, "PUT", "orbit-lake", f"warehouse/daily/dt={ymd(t0-86400,'-')}/_SUCCESS", 0)
        t = L.a + d * 86400 + 2.2 * 3600
        for db in ("orders", "billing", "users", "audit"): L.mpu(bak, t, "orbit-backups", f"pg/{db}/{ymd(t,'-')}.dump.zst", int(r.uniform(1.5, 5) * 1024 * MB), 64 * MB); t += 900
    for t in L.times(3600, day(13, .04)): k = f"warehouse/daily_agg/{r.choice(['sales','traffic','retention','funnel'])}/{L.zipf(90):03d}.json"; L.do(das, t, "GET", "orbit-lake", k, szof(k, 90 * KB))
    for t in L.times(2000, day(11, .3)): k = f"features/v7/user_bucket={L.zipf(512):03d}/f.npy"; L.do(ml, t, "GET", "orbit-ml", k, szof(k, 3 * MB, .2))
    L.lifecycle("orbit-lake", lambda t: f"raw/events/dt=2026-08-18/hour={r.randrange(24):02d}/{hx(r,32)}.json.gz", 300); L.noise(["orbit-lake", "orbit-ml"])
    return L, []

def zl03(bad=True):
    """video; the dash/ folder 2.4 times slower from 09:12 on, hls/ as before"""
    L = Log(5603 + 100 * (not bad), "2026-11-18T00:00:00" if bad else "2026-11-17T00:00:00", 24); r = L.r; T = ts("2026-11-18T09:12:00")
    pb = Svc("playback-origin", "vx-playback-origin", "go", 12, "go")
    tr = Svc("transcoder", "vx-transcoder-batch", "ecs", 6, "boto", thr=90)
    sub = Svc("subtitle-service", "vx-subtitles", "js", 3, "js")
    ana = Svc("qoe-collector", "vx-qoe-firehose", "lambda", 5, "boto_lambda")
    rec = Svc("recommender", "vx-recommender", "java", 4, "java")
    if bad: L.slow_rules.append(lambda e: 2.4 if e["b"] == "vx-prod-video" and e["k"].startswith("dash/") and e["t"] >= T and e["op"] == "GET" else 1)
    pro = day(20, .18)
    for t in L.times(10500, pro):
        i = L.zipf(3000, 3); tid = f"t{i*7919%100000:05d}"
        if r.random() < .72: k = f"hls/{tid}/{r.choice(['1080p','720p','480p'])}/seg_{r.randrange(900):05d}.ts"
        else: k = f"dash/{tid}/v{r.randrange(4)}/chunk-{r.randrange(900):05d}.m4s"
        L.do(pb, t, "GET", "vx-prod-video", k, szof(k, 1.3 * MB, .45))
    for t in L.times(46, day(10, .3)):
        tid = f"t{r.randrange(100000):05d}"; L.do(tr, t, "GET", "vx-prod-mezzanine", f"in/{tid}.mxf", int(r.uniform(1, 6) * 1024 * MB), sent=64 * MB)
        for j in range(r.randint(30, 80)):
            t += r.uniform(.5, 4); k = f"hls/{tid}/720p/seg_{j:05d}.ts" if j % 3 else f"dash/{tid}/v1/chunk-{j:05d}.m4s"; L.do(tr, t, "PUT", "vx-prod-video", k, szof(k, 1.3 * MB, .45))
    for t in L.times(1900, pro): k = f"subtitles/t{L.zipf(3000,3)*7919%100000:05d}/{r.choice(['en','de','es','pl','tr'])}.vtt"; L.do(sub, t, "GET", "vx-prod-video", k, szof(k, 60 * KB), miss=.05)
    for t in L.every(45): L.do(ana, t, "PUT", "vx-prod-qoe", f"beacons/{ymd(t)}/{dt(t).hour:02d}/qoe-1-{int(t)}-{hx(r,8)}.gz", int(r.lognormvariate(13.5, .3)))
    for t in L.times(1500, day(20, .3)): k = f"models/candidates/shard-{r.randrange(64):02d}.bin"; L.do(rec, t, "GET", "vx-prod-reco", k, szof(k, 5 * MB, .1))
    L.noise(["vx-prod-video", "vx-prod-reco"], n=3)
    return L, [P("reads of this folder are slower; the same role's reads of hls/ are not", "vx-playback-origin", "vx-prod-video/dash/", iso(T), None, 2.4)]

def zl04():
    """trail, 2 days; a small writer falls silent, the reader of its files finds none"""
    L = Log(5604, "2026-11-24T00:00:00", 48); r = L.r; T = ts("2026-11-25T05:48:00")
    tel = Svc("telemetry-ingest", "fleet-telemetry-ingest", "ecs", 3, "java")
    cmp_ = Svc("telemetry-compactor", "fleet-telemetry-compactor", "glue", 4, "spark")
    mp = Svc("map-tiles", "fleet-map-tiles", "go", 6, "go")
    fw = Svc("firmware-gateway", "fleet-firmware-gateway", "js", 5, "js", deploys=[ts("2026-11-25T10:15:00")])
    rep = Svc("trip-report", "fleet-trip-report", "lambda", 6, "boto_lambda")
    raw = []
    for t in L.times(1900, day(14, .35), b=T):
        k = f"raw/{ymd(t)}/{dt(t).hour:02d}/part-{hx(r,12)}.avro"; z = int(r.lognormvariate(13.8, .3)); last = t; raw.append((t, k, z)); L.do(tel, t, "PUT", "fleet-prod-telemetry", k, z)
    h = L.a + 3600 + 420
    while h < L.b:
        w0 = h // 3600 * 3600 - 3600; got = [x for x in raw if w0 <= x[0] < w0 + 3600]
        t = L.list_(cmp_, h + r.random() * 20, "fleet-prod-telemetry", f"raw/{ymd(w0)}/{dt(w0).hour:02d}/", 1, len(got))
        for _, k, z in got: t += r.random() * .5; L.do(cmp_, t, "GET", "fleet-prod-telemetry", k, z)
        if got: L.do(cmp_, t + 9, "PUT", "fleet-prod-telemetry", f"hourly/{ymd(w0)}/{dt(w0).hour:02d}.parquet", sum(z for *_, z in got) // 3)
        h += 3600
    for t in L.times(7600, day(15, .15)): z = r.choice([10, 12, 13, 14]); k = f"v3/{z}/{L.zipf(900)}/{L.zipf(900)}.pbf"; L.do(mp, t, "GET", "fleet-prod-maps", k, szof(k, 30 * KB), miss=.02)
    for t in L.times(2200, flat): L.do(fw, t, "HEAD" if r.random() < .7 else "GET", "fleet-prod-firmware", f"ota/{r.choice(['tcu-a','tcu-b','cam'])}/{r.choice(['4.1.2','4.1.3','4.2.0'])}/image.bin", 48211968)
    for t in L.times(1400, day(17, .05)): L.do(rep, t, "PUT", "fleet-prod-reports", f"trips/{ymd(t)}/{uuid.UUID(int=r.getrandbits(128))}.pdf", int(r.lognormvariate(12, .4)))
    L.noise(["fleet-prod-maps"], n=4)
    return L, [P("stopped writing altogether (no error, no write until the end of the log); in consequence fleet-telemetry-compactor lists empty hours and reads nothing", "fleet-telemetry-ingest", "fleet-prod-telemetry/raw/", iso(last))]

def zl05():
    """lake, 12h; a backfill is throttled in bursts"""
    L = Log(5605, "2026-11-12T06:00:00", 12); r = L.r
    D = "2026-11-12T"; bursts = [(ts(D + a), ts(D + b), p) for a, b, p in (("10:21:00", "10:32:30", .31), ("11:47:00", "11:54:00", .24), ("13:05:00", "13:23:00", .38), ("15:40:30", "15:49:00", .27))]
    bf = Svc("backfill", "data-backfill-emr", "emr", 20, "spark", thr=60)
    st = Svc("stream-sink", "data-stream-sink", "java", 6, "java")
    q = Svc("trino", "data-trino-worker", "ec2", 10, "java", deploys=[])
    cat = Svc("doc-store", "app-doc-store", "js", 6, "js")
    web = Svc("export-api", "app-export-api", "boto", 3, "boto")
    hot = lambda e: e["b"] == "kite-prod-lake" and e["k"].startswith("events_v2/")
    def thr(e):
        if hot(e):
            for a, b, p in bursts:
                if a <= e["t"] < b and r.random() < (p if e["s"] is bf else p * .35): return (503, "SlowDown")
    L.err_rules.append(thr)
    def bk(t):
        d = f"{ymd(ts('2026-09-01T00:00:00') + 86400 * (int((t - L.a) // 1500)), '-')}"
        k = f"events_v2/dt={d}/part-{r.randrange(400):05d}-{hx(r,8)}.c000.zstd.parquet"
        if r.random() < .6: L.do(bf, t, "PUT", "kite-prod-lake", k, int(r.lognormvariate(15.5, .4)))
        else: k = f"events_v1/dt={d}/part-{r.randrange(900):05d}.gz"; L.do(bf, t, "GET", "kite-prod-lake", k, szof(k, 9 * MB, .3))
    for t in L.times(5200, flat, a=ts(D + "08:30:00"), b=ts(D + "17:10:00")): bk(t)
    for a, b, _ in bursts:
        for t in L.times(86400 * 1.5, flat, a, b): bk(t)
    for t in L.times(3800, day(12, .3)): L.do(st, t, "PUT", "kite-prod-lake", f"events_v2/dt={ymd(t,'-')}/stream-{r.randrange(24):02d}-{int(t*1000)}.parquet", int(r.lognormvariate(14, .4)))
    for t in L.times(7600, day(12, .1)): k = f"events_v2/dt=2026-11-{12-L.zipf(11):02d}/part-{r.randrange(300):05d}.zstd.parquet"; z = szof(k, 120 * MB, .3); L.do(q, t, "GET", "kite-prod-lake", k, z, sent=min(z, int(r.lognormvariate(14.2, .8))))
    for t in L.times(6500, day(13, .1)): i = L.zipf(60000, 1.5); k = f"tenants/{i%211:03d}/docs/{i:06x}.bin"; L.do(cat, t, "GET" if r.random() < .8 else "PUT", "kite-prod-docs", k, szof(k, 180 * KB, 1))
    for t in L.times(90, day(14, .1)): L.mpu(web, t, "kite-prod-exports", f"csv/{hx(r,10)}.csv.gz", int(r.uniform(20, 120) * MB), 8 * MB) if r.random() > .04 else L.mpu(web, t, "kite-prod-exports", f"csv/{hx(r,10)}.csv.gz", 60 * MB, 8 * MB, complete=False, abort=True, stop=3)
    L.noise(["kite-prod-lake", "kite-prod-docs"], n=3)
    w = ", ".join(f"{iso(a)[11:16]}-{iso(b)[11:16]}" for a, b, _ in bursts)
    return L, [P(f"throttled (503 SlowDown) in four bursts ({w}) as the backfill floods the folder; other roles on it catch a few", "data-backfill-emr", "kite-prod-lake/events_v2/", iso(bursts[0][0]), iso(bursts[-1][1]))]

def zl06(bad=True):
    """SaaS; since a deploy the flags object is read from S3 for every page"""
    L = Log(5606 + 100 * (not bad), "2026-12-03T00:00:00" if bad else "2026-12-02T00:00:00", 24); r = L.r; T = ts("2026-12-03T11:24:00")
    web = Svc("web-frontend", "acme-web-frontend", "js", 8, "js", deploys=[T] if bad else [])
    att = Svc("attachments-api", "acme-attachments-api", "go", 5, "go")
    mail = Svc("mail-inbound", "acme-mail-inbound", "lambda", 7, "boto_lambda")
    pdf = Svc("pdf-worker", "acme-pdf-worker", "ecs", 3, "java", lat=1.1)
    bil = Svc("billing-export", "acme-billing-export", "boto", 1, "boto")
    F = ("acme-prod-config", "flags/feature-flags.json")
    for p in range(8):   # cached for ten minutes in each pod
        for t in L.every(600, b=T if bad else None): L.do(web, t, "GET", *F, 41877, rep=p, miss=0)
    for t in L.times(12500, day(14, .08)):   # a page view; one in two needs an object of the tenant
        if bad and t >= T: L.do(web, t, "GET", *F, 41877, miss=0)
        if r.random() < .5: k = f"branding/{L.zipf(1400):05d}/{r.choice(['logo.svg','theme.json'])}"; L.do(web, t + .04, "GET", "acme-prod-assets", k, szof(k, 9 * KB))
    for t in L.times(4300, day(14, .08)): k = f"att/{L.zipf(1400):05d}/{r.randrange(10**6):06d}"; L.do(att, t, "GET" if r.random() < .63 else "PUT", "acme-prod-attachments", k, szof(k, 350 * KB, 1.2))
    for t in L.times(1500, day(12, .2)): k = f"mime/{hx(r,20)}"; z = int(r.lognormvariate(10.8, 1)); L.do(mail, t, "PUT", "acme-prod-mail", k, z); L.do(mail, t + r.uniform(1, 6), "GET", "acme-prod-mail", k, z, miss=0)
    for t in L.times(900, day(15, .05)): L.do(pdf, t, "PUT", "acme-prod-attachments", f"rendered/{ymd(t)}/{hx(r,12)}.pdf", int(r.lognormvariate(12.2, .5)))
    t = L.a + 2 * 3600 + 340
    for i in range(420): L.do(bil, t, "PUT", "acme-prod-billing", f"usage/{ymd(t)}/tenant-{i:05d}.csv", int(r.lognormvariate(10, 1))); t += r.uniform(.4, 2)
    L.noise(["acme-prod-assets", "acme-prod-attachments"], n=4)
    return L, [P("one object read from S3 for every page view since a deploy (before: once in ten minutes in each pod)", "acme-web-frontend", "acme-prod-config/flags/feature-flags.json", iso(T))]

def zl07():
    """healthy traces, 8h; a deploy, leases lost by 412, a polled pointer"""
    L = Log(5607, "2026-11-19T09:00:00", 8); r = L.r; D = ts("2026-11-19T13:02:00")
    co = Svc("checkout", "x", "eks", 6, "java", deploys=[D], ver=["2026.11.17-1", "2026.11.19-2"])
    pr = Svc("pricing", "x", "eks", 4, "go", ver="3.18.0")
    sch = Svc("scheduler", "x", "eks", 5, "go", ver="0.44.1", miss=0)
    rc = Svc("receipt-writer", "x", "eks", 3, "boto", ver="1.9.3")
    for t in L.times(11000, day(14, .1)): k = f"carts/{L.zipf(99999,1.2):05d}.json"; L.do(co, t, "GET" if r.random() < .6 else "PUT", "lumen-prod-sessions", k, szof(k, 5 * KB), miss=.015)
    for p in range(4):
        for t in L.every(20): 
            L.do(pr, t, "GET", "lumen-prod-pricing", "current/VERSION", 41, rep=p, miss=0)
        for t in L.every(1800):
            for j in range(24): L.do(pr, t + j * .05, "GET", "lumen-prod-pricing", f"tables/2026-11-19/{j:02d}.bin", 2 * MB + j * 1000, rep=p)
    for t in L.every(30):   # five replicas race for the lease, one wins
        win = r.randrange(5)
        for p in range(5):
            if p == win or r.random() < .35: L.do(sch, t + r.random() * .2 + (p != win) * .2, "PUT", "lumen-prod-coordination", "leases/cron-leader.json", 188, rep=p, **({} if p == win else dict(st=412, err="PreconditionFailed")))
    for t in L.times(4200, day(14, .1)): L.do(rc, t, "PUT", "lumen-prod-receipts", f"{ymd(t)}/{hx(r,16)}.pdf", int(r.lognormvariate(11.5, .3)))
    return L, []

def zl08():
    """maps, 2 days; a sync that lists everything every 5 minutes; a small folder 8 times slower for a while"""
    L = Log(5608, "2026-12-08T00:00:00", 48); r = L.r; A, B = ts("2026-12-09T12:40:00"), ts("2026-12-09T15:25:00")
    syn = Svc("partner-sync", "gis-partner-sync", "ec2", 1, "cli")
    tile = Svc("tile-server", "gis-tile-server", "eks", 7, "go")
    sat = Svc("imagery-ingest", "gis-imagery-ingest", "ecs", 4, "boto", thr=85)
    geo = Svc("geocoder", "gis-geocoder", "java", 3, "java")
    sty = Svc("style-editor", "gis-style-editor", "js", 2, "js")
    L.slow_rules.append(lambda e: 8 if e["k"].startswith("terrain/") and e["b"] == "gis-prod-tiles" and A <= e["t"] < B else 1)
    for t in L.every(300, .01):
        t = L.list_(syn, t, "gis-prod-partner", "delivery/", r.choice([21, 21, 21, 22]), r.randint(300, 420))
        for _ in range(r.choice([0, 0, 0, 1, 1, 2])): t += .2; k = f"delivery/{r.choice(['osm','here','ign'])}/{ymd(t)}/{hx(r,8)}.geojson.gz"; L.do(syn, t, "GET", "gis-prod-partner", k, szof(k, 700 * KB))
    for t in L.times(5600, day(13, .12)):
        if r.random() < .12: k = f"terrain/z{r.randint(10,14)}/{L.zipf(300)}/{L.zipf(300)}.png"; m = 70 * KB
        else: k = f"{r.choice(['streets','streets','satellite'])}/z{r.randint(8,16)}/{L.zipf(800)}/{L.zipf(800)}.webp"; m = 24 * KB
        L.do(tile, t, "GET", "gis-prod-tiles", k, szof(k, m), miss=.011)
    for t in L.times(34, day(10, .4)): L.mpu(sat, t, "gis-prod-imagery", f"scenes/{ymd(t)}/S2_{hx(r,8)}.tif", int(r.uniform(150, 500) * MB), 32 * MB)
    for t in L.times(1500, day(15, .1)): k = f"index/shard-{r.randrange(128):03d}.fst"; L.do(geo, t, "GET", "gis-prod-geocode", k, szof(k, 4 * MB, .2), sent=65536)
    for t in L.times(350, day(12, .01)): L.do(sty, t, r.choice(["GET", "GET", "PUT"]), "gis-prod-tiles", f"styles/{r.randrange(40)}/style.json", 30000 + r.randrange(2000))
    L.noise(["gis-prod-tiles"], n=5); L.lifecycle("gis-prod-imagery", lambda t: f"scratch/{hx(r,12)}.tif", 90)
    return L, [P("lists the whole folder (21+ pages) every 5 minutes to read about one object: some 30 listings for one read", "gis-partner-sync", "gis-prod-partner/delivery/", iso(L.a)),
               P("reads of one small folder slower, recovered", "gis-tile-server", "gis-prod-tiles/terrain/", iso(A), iso(B), 8)]

def zl09():
    """healthy build and table platform: pointer polling, cache misses, lost conditional writes"""
    L = Log(5609, "2026-11-25T00:00:00", 24); r = L.r; D = ts("2026-11-25T10:40:00")
    bz = Svc("remote-cache", "ci-remote-cache", "go", 6, "go", miss=0)
    rd = Svc("ranking-loader", "srch-ranking-loader", "java", 6, "java", miss=0, deploys=[D])
    dl = Svc("delta-writer", "srch-delta-writer", "emr", 5, "spark", miss=0)
    im = Svc("avatar-service", "app-avatar-service", "js", 5, "js", deploys=[ts("2026-11-25T14:20:00")])
    nb = Svc("nightly-snapshot", "ops-nightly-snapshot", "ec2", 1, "cli", thr=30)
    for p in range(6):
        for t in L.every(60):
            new = r.random() < .1
            L.do(rd, t, "GET", "quill-prod-models", "ranking/latest.json", 212, rep=p, **({} if new else dict(st=304)))
    for t in L.times(5200, day(13, .06)):
        k = f"cas/{hx(r,2)}/{hx(r,62)}"; z = int(r.lognormvariate(10.5, 1.5))
        if r.random() < .46: L.do(bz, t, "HEAD", "quill-ci-cache", k, miss=1); L.do(bz, t + r.uniform(1, 40), "PUT", "quill-ci-cache", k, z)
        else: L.do(bz, t, "HEAD", "quill-ci-cache", k, z); L.do(bz, t + .03, "GET", "quill-ci-cache", k, z)
    v = 48210
    for t in L.times(900, day(13, .5)):
        for _ in range(r.randint(1, 3)): L.do(dl, t, "PUT", "quill-prod-tables", f"clicks/part-{hx(r,12)}.snappy.parquet", int(r.lognormvariate(15.5, .5)))
        L.do(dl, t + 2, "GET", "quill-prod-tables", "clicks/_delta_log/_last_checkpoint", 74)
        if r.random() < .22: L.do(dl, t + 2.2, "PUT", "quill-prod-tables", f"clicks/_delta_log/{v:020d}.json", 1900, st=412, err="PreconditionFailed"); 
        v += 1; L.do(dl, t + 2.5, "PUT", "quill-prod-tables", f"clicks/_delta_log/{v:020d}.json", int(r.uniform(1500, 2600)))
    for t in L.times(5200, day(18, .1)): k = f"avatars/{L.zipf(40000):05d}/96.webp"; L.do(im, t, "GET", "quill-prod-avatars", k, szof(k, 5 * KB, .3), miss=.03)
    for i in range(5): L.mpu(nb, L.a + 3 * 3600 + i * 1200, "quill-ops-snapshots", f"{ymd(L.a,'-')}/vol-{i}.img.zst", int(r.uniform(2, 5) * 1024 * MB), 64 * MB)
    L.noise(["quill-prod-models", "quill-prod-avatars"]); L.lifecycle("quill-ci-cache", lambda t: f"cas/{hx(r,2)}/{hx(r,62)}", 700)
    return L, []

def zl10():
    """payments traces, 10h; 500s in one bucket for 73 minutes; a folder slower later on"""
    L = Log(5610, "2026-12-10T08:00:00", 10); r = L.r; D = "2026-12-10T"; A, B, S = ts(D + "12:05:00"), ts(D + "13:18:00"), ts(D + "15:36:00")
    rs = Svc("receipts-api", "x", "eks", 4, "java", ver="5.2.0")
    lg = Svc("ledger-query", "x", "eks", 3, "go", ver="2.0.7")
    fr = Svc("fraud-scorer", "x", "eks", 5, "boto", ver="2026.49.1")
    st = Svc("statement-builder", "x", "eks", 2, "boto", ver="1.12.0", deploys=[])
    ar = Svc("archive-mover", "x", "eks", 2, "go", ver="0.9.4")
    L.err_rules.append(lambda e: (500, "InternalError") if e["b"] == "pay-prod-receipts" and A <= e["t"] < B and r.random() < .22 else None)
    L.slow_rules.append(lambda e: 5 if e["b"] == "pay-prod-ledger" and e["k"].startswith("snapshots/") and e["t"] >= S else 1)
    for t in L.times(6500, day(13, .2)): k = f"r/{L.zipf(256,1):02x}/{hx(r,14)}.json"; L.do(rs, t, "PUT" if r.random() < .7 else "GET", "pay-prod-receipts", k, int(r.lognormvariate(8.2, .5)))
    for t in L.times(3600, day(14, .2)):
        k = f"snapshots/{2026-L.zipf(3)}/acct-{L.zipf(4000):05d}.parquet" if r.random() < .3 else f"journal/2026/12/{r.randint(1,10):02d}/{L.zipf(600):04d}.parquet"; L.do(lg, t, "GET", "pay-prod-ledger", k, szof(k, 400 * KB, .5))
    for t in L.times(9000, day(13, .2)): k = f"profiles/{L.zipf(50000):05d}.msgpack"; L.do(fr, t, "GET", "pay-prod-fraud", k, szof(k, 11 * KB), miss=.02)
    for t in L.times(800, day(11, .2)): L.do(st, t, "GET", "pay-prod-receipts", f"r/{hx(r,2)}/{hx(r,14)}.json", int(r.lognormvariate(8.2, .5))); L.do(st, t + 1, "PUT", "pay-prod-statements", f"2026-12/{hx(r,10)}.pdf", int(r.lognormvariate(12, .3)))
    for t in L.every(600):
        t = L.list_(ar, t, "pay-prod-ledger", "journal/2026/12/", 1)
        for _ in range(r.randint(3, 9)): t += .3; k = f"journal/2026/11/{r.randint(1,30):02d}/{r.randrange(600):04d}.parquet"; L.do(ar, t, "GET", "pay-prod-ledger", k, szof(k, 400 * KB, .5)); L.do(ar, t + .2, "PUT", "pay-prod-archive", k, szof(k, 400 * KB, .5))
    return L, [P("about one request in five to this bucket answered 500 InternalError, for every service that uses it; recovered", "receipts-api, statement-builder", "pay-prod-receipts", iso(A), iso(B)),
               P("reads of this folder slower; journal/ is not", "ledger-query", "pay-prod-ledger/snapshots/", iso(S), None, 5)]

def zl11():
    """healthy trail: dedupe checks by 404, nightly load, deploy"""
    L = Log(5611, "2026-11-26T00:00:00", 24); r = L.r
    sc = Svc("doc-scanner", "lex-doc-scanner", "lambda", 9, "boto_lambda", miss=0)
    vw = Svc("viewer-api", "lex-viewer-api", "boto", 6, "boto", deploys=[ts("2026-11-26T15:04:00"), ts("2026-11-26T16:31:00")])
    nl = Svc("nightly-reindex", "lex-nightly-reindex", "emr", 8, "spark")
    thm = Svc("thumbnailer", "lex-thumbnailer", "ecs", 3, "js")
    for t in L.times(2300, day(10, .05)):
        k = f"blobs/{hx(r,2)}/{hx(r,62)}"; dup = r.random() < .3; z = int(r.lognormvariate(12.5, 1))
        L.do(sc, t, "HEAD", "lex-prod-documents", k, z, miss=0 if dup else 1)
        if not dup: L.do(sc, t + .2, "PUT", "lex-prod-documents", k, z)
    docs = [f"blobs/{hx(r,2)}/{hx(r,62)}" for _ in range(6000)]
    for t in L.times(5400, day(13, .07)): k = docs[L.zipf(6000)]; L.do(vw, t, "GET", "lex-prod-documents", k, szof(k, 270 * KB, 1))
    t0 = L.a + 1.5 * 3600
    L.list_(nl, t0, "lex-prod-documents", "blobs/", 40)
    for t in L.times(3200 * 24 / 2.5, flat, t0 + 30, t0 + 30 + 2.5 * 3600): k = docs[r.randrange(6000)]; L.do(nl, t, "GET", "lex-prod-documents", k, szof(k, 270 * KB, 1))
    for i in range(64): L.do(nl, t0 + 2.55 * 3600 + i * 2, "PUT", "lex-prod-index", f"{ymd(t0,'-')}/segment-{i:03d}.bin", int(r.uniform(80, 200) * MB))
    L.do(nl, t0 + 2.6 * 3600, "PUT", "lex-prod-index", "CURRENT", 11)
    for p in range(3):
        for t in L.every(120): L.do(vw, t, "GET", "lex-prod-index", "CURRENT", 11, rep=p, miss=0)
    for t in L.times(1500, day(11, .05)): L.do(thm, t, "PUT", "lex-prod-previews", f"p/{hx(r,16)}/1.png", int(r.lognormvariate(11, .4)))
    L.noise(["lex-prod-documents"], n=5)
    return L, []

def zl12():
    """US app, 30h; uploads no longer completed since a release; one folder refused for an evening"""
    L = Log(5612, "2026-12-01T18:00:00", 30); r = L.r; T = ts("2026-12-02T10:50:00"); A, B = ts("2026-12-02T19:15:00"), ts("2026-12-02T22:40:00")
    up = Svc("mobile-upload-api", "mob-upload-api", "go", 5, "go", deploys=[T], thr=6)
    rp = Svc("report-builder", "fin-report-builder", "boto", 2, "boto")
    fd = Svc("feed-api", "mob-feed-api", "java", 8, "java", deploys=[ts("2026-12-02T17:30:00")])
    mod = Svc("moderation", "trust-moderation-lambda", "lambda", 8, "boto_lambda")
    lg = Svc("fluentbit", "k8s-node-instance-role", "ec2", 9, "go")
    et = Svc("nightly-etl", "data-nightly-etl", "emr", 6, "spark")
    L.err_rules.append(lambda e: (403, "AccessDenied") if e["s"] is rp and e["op"] == "GET" and e["k"].startswith("finance/") and A <= e["t"] < B else None)
    pro = day(20, .1)
    for t in L.times(620, pro):
        k = f"uploads/{ymd(t)}/{uuid.UUID(int=r.getrandbits(128))}.mov"; z = int(r.uniform(12, 70) * MB); u = r.random()
        if t >= T and u < .63: L.mpu(up, t, "pika-prod-ugc", k, z, 8 * MB, complete=False, par=3)
        elif u > .985: L.mpu(up, t, "pika-prod-ugc", k, z, 8 * MB, complete=False, abort=True, stop=2, par=3)
        else:
            L.mpu(up, t, "pika-prod-ugc", k, z, 8 * MB, par=3); L.do(mod, t + z / MB / 12 + 8, "GET", "pika-prod-ugc", k, z, miss=0)
    for t in L.times(900, pro): k = f"{r.choice(['finance','finance','growth','ops','sales'])}/extracts/{L.zipf(200):03d}.csv"; L.do(rp, t, "GET", "pika-prod-reporting", k, szof(k, 240 * KB))
    for t in L.times(130, pro): L.do(rp, t, "PUT", "pika-prod-reporting", f"out/{ymd(t)}/{hx(r,10)}.xlsx", int(r.lognormvariate(12, .5)))
    for t in L.times(9800, pro): k = f"posts/{L.zipf(30000):05d}/card.webp"; L.do(fd, t, "GET", "pika-prod-feed", k, szof(k, 45 * KB, .4), miss=.008)
    for t in L.times(3600, day(20, .5)): L.do(lg, t, "PUT", "pika-prod-logs", f"cluster-a/{ymd(t)}/{dt(t).hour:02d}{dt(t).minute:02d}-{hx(r,10)}.gz", int(r.lognormvariate(11.5, .7)))
    t0 = ts("2026-12-02T07:00:00")
    for t in L.times(1600 * 24 / 1.6, flat, t0, t0 + 1.6 * 3600): k = f"cluster-a/2026/12/01/{r.randrange(24):02d}{r.randrange(60):02d}-{hx(r,10)}.gz"; L.do(et, t, "GET", "pika-prod-logs", k, szof(k, 100 * KB))
    L.noise(["pika-prod-feed", "pika-prod-ugc"], n=5); L.lifecycle("pika-prod-logs", lambda t: f"cluster-a/2026/11/02/{r.randrange(24):02d}{r.randrange(60):02d}-{hx(r,10)}.gz", 240, at=1.1)
    return L, [P("about 6 in 10 multipart uploads are neither completed nor aborted since a release, no error shown", "mob-upload-api", "pika-prod-ugc/uploads/", iso(T)),
               P("reads of one folder refused (403 AccessDenied), its other folders are fine; recovered", "fin-report-builder", "pika-prod-reporting/finance/", iso(A), iso(B))]

def main():
    truth = {}
    W = {"zl04": (write_trail, "json"), "zl11": (write_trail, "json"), "zl07": (write_otlp, "json"), "zl10": (write_otlp, "json")}
    for f in (zl01, zl02, zl03, zl04, zl05, zl06, zl07, zl08, zl09, zl10, zl11, zl12):
        n = f.__name__; w, ext = W.get(n, (write_access, "log"))
        L, pr = f()
        kw = {"disorder": 25} if n in ("zl05", "zl09") else {}
        if n in ("zl08", "zl12"): kw["region"] = "us-east-1"
        print(n, w(L, f"{HERE}/{n}.{ext}", **kw), len(pr))
        truth[n] = {"right": not pr, "problems": pr}
        if n in ("zl03", "zl06"):
            L, _ = f(False); print(n + "-before", w(L, f"{HERE}/{n}-before.{ext}", **kw))
    with open(f"{HERE}/truth.json", "w") as o: json.dump(truth, o, indent=1); o.write("\n")
main()
