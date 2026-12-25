#!/usr/bin/env bash
# The CLI's archive, as a release ships it: the binary, its manual pages and
# its completions in dist/sonde-NAME.tar.gz (a .zip on Windows, completions
# alone), its SHA-256 beside it. Refused when the binary has no web viewer in
# it (`sonde share`).
#
#   scripts/cli-archive.sh target/release/sonde macos-aarch64
set -euo pipefail
bin="$1" name="sonde-$2"
# one file: its viewer, and Native Shell's linked stylesheet set in it
page=share-check.html
"$bin" share crates/analysis/tests/fixtures/delta.sonde -o "$page"
for has in 'id="sonde-files"' '<style>'; do
  grep -q "$has" "$page" || { echo "::error::the shared page has no viewer ($has)"; exit 1; }
done
if grep -q '<link rel="stylesheet"' "$page"; then echo "::error::the shared page links a stylesheet"; exit 1; fi
rm "$page"
# (packed in a folder of its own: dist/ may hold the app too)
out="$PWD/dist"
work=dist/.cli
rm -rf "$work"
mkdir -p "$work/completions"
if [ "${bin##*.}" = exe ]; then
  cp "$bin" "$work/sonde.exe"
  "$work/sonde.exe" completions powershell > "$work/completions/sonde.ps1"
  (cd "$work" && 7z a -tzip -bso0 "$name.zip" sonde.exe completions)
  file="$name.zip"
else
  cp "$bin" "$work/sonde"
  "$work/sonde" man "$work/man/man1"
  "$work/sonde" completions bash > "$work/completions/sonde.bash"
  "$work/sonde" completions zsh > "$work/completions/_sonde"
  "$work/sonde" completions fish > "$work/completions/sonde.fish"
  tar -C "$work" -czf "$work/$name.tar.gz" sonde man completions
  file="$name.tar.gz"
fi
mv "$work/$file" "$out/$file"
rm -r "$work"
# "<sha>  <file>", as shasum writes it (no "*" of a binary mode)
if command -v sha256sum >/dev/null 2>&1; then sum="$(sha256sum < "$out/$file")"; else sum="$(shasum -a 256 < "$out/$file")"; fi
echo "${sum%% *}  $file" | tee "$out/$file.sha256"
