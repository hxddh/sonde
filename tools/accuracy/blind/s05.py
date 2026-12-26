"""Deploy the documentation site: build it into a folder, then push the folder to the web bucket."""
import hashlib
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import boto3
from boto3.s3.transfer import TransferConfig
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
SITE = "s05/www/"
FOREVER = "public, max-age=31536000, immutable"
REVALIDATE = "no-cache"
s3 = boto3.client("s3")

PAGE = """<!doctype html>
<html><head><title>{title}</title><link rel="stylesheet" href="/{css}"></head>
<body><img src="/{logo}" alt=""><h1>{title}</h1>{text}<script src="/{js}"></script></body></html>
"""


def asset(root, name, text):
    """Write an asset under a name that carries its hash; return the path pages link to."""
    stem, ext = name.rsplit(".", 1)
    path = root / "assets" / f"{stem}.{hashlib.sha256(text.encode()).hexdigest()[:10]}.{ext}"
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text)
    return path.relative_to(root).as_posix()


def build(root):
    css = asset(root, "site.css", "body{font:16px/1.5 sans-serif;max-width:46rem}\n" * 40)
    js = asset(root, "search.js", "document.addEventListener('keyup',e=>find(e.key));\n" * 60)
    logo = asset(root, "logo.svg", "<svg xmlns='http://www.w3.org/2000/svg'><circle r='9'/></svg>")
    for n in range(24):
        page = root / "guide" / f"chapter-{n:02d}" / "index.html"
        page.parent.mkdir(parents=True)
        page.write_text(PAGE.format(title=f"Chapter {n}", css=css, js=js, logo=logo,
                                    text="<p>Lorem ipsum dolor sit amet.</p>\n" * (20 + n)))
    (root / "index.html").write_text(PAGE.format(title="Guide", css=css, js=js, logo=logo, text=""))


def push(root, files, cache):
    config = TransferConfig(use_threads=False)

    def send(path):
        s3.upload_file(
            str(path),
            BUCKET,
            SITE + path.relative_to(root).as_posix(),
            ExtraArgs={"CacheControl": cache},
            Config=config,
        )

    with ThreadPoolExecutor(8) as pool:
        list(pool.map(send, files))
    return len(files)


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        build(root)
        files = [p for p in root.rglob("*") if p.is_file()]
        pages = [p for p in files if p.suffix == ".html"]
        assets = [p for p in files if p.suffix != ".html"]
        # Assets first, so that no page goes live before what it links to.
        sent = push(root, assets, FOREVER) + push(root, pages, REVALIDATE)
    print("deployed", sent, "files")


if __name__ == "__main__":
    main()
