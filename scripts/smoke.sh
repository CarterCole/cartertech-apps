#!/usr/bin/env bash
# End to end, the "done" condition of docs/design.md's first slice: run the server, send it a
# message with a tracking pixel and a unique canary string over real SMTP with STARTTLS
# (trusting only a certificate made here), read it back with a device key, and find the canary nowhere in the database, the blob directory or the log.
# The database is migrated by an owner role and served as a restricted one, which row-level
# security binds: neither is a superuser.
# On the way: only a receive-key record signed by the account's own Kith identity is taken,
# and once that device is revoked, new mail gets 451. Uses a throwaway ("trial") identity.
#
#   scripts/smoke.sh      needs Docker, cargo, python3, openssl and curl
#
# Uses the throwaway Postgres of scripts/test-db.sh in a database of its own, and stops the
# container afterwards unless it was already running. Respects CARGO_TARGET_DIR.
set -euo pipefail
cd "$(dirname "$0")/.."

PG=openworkplace-test-pg
tmp=""
db=""
owner=""
app=""
server=""
db_started=""

cleanup() {
  status=$?
  set +e
  if [ -n "$server" ]; then
    kill -TERM "$server" 2>/dev/null
    for _ in $(seq 1 50); do kill -0 "$server" 2>/dev/null || break; sleep 0.1; done
    kill -KILL "$server" 2>/dev/null
    wait "$server" 2>/dev/null
  fi
  if [ "$status" -ne 0 ] && [ -n "$tmp" ] && [ -f "$tmp/server.log" ]; then
    echo "--- last lines of the server log ---" >&2
    grep -v ' TRACE ' "$tmp/server.log" | tail -n 30 >&2
  fi
  if [ -n "$db_started" ]; then
    scripts/test-db.sh stop >/dev/null
  elif [ -n "$db" ]; then
    docker exec "$PG" psql -q -U postgres -c "DROP DATABASE IF EXISTS $db WITH (FORCE)" >/dev/null
  fi
  [ -n "$tmp" ] && rm -rf "$tmp"
  # A container that was already running keeps the roles made here, unless dropped.
  if [ -z "$db_started" ] && [ -n "$owner" ]; then
    docker exec "$PG" psql -q -U postgres -c "DROP ROLE IF EXISTS $app, $owner" >/dev/null
  fi
  if [ "$status" -eq 0 ]; then echo "smoke: PASS";else echo "smoke: FAIL (exit $status)" >&2; fi
  exit "$status"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

fail() { echo "smoke: $*" >&2; exit 1; }
step() { echo "smoke: $*"; }
# has FILE TEXT: the file contains the text, taken literally.
has() { grep -qF -- "$2" "$1" || fail "expected '$2' in $(basename "$1"):
$(cat "$1")"; }

for tool in docker cargo python3 openssl curl; do
  command -v "$tool" >/dev/null || fail "$tool is not installed"
done
docker info >/dev/null 2>&1 || fail "Docker is not available"

step "building"
cargo build --quiet -p openworkplace-server
target=$(cargo metadata --format-version 1 --no-deps |
  python3 -I -c 'import json, sys; print(json.load(sys.stdin)["target_directory"])')
bin="$target/debug/openworkplace"
[ -x "$bin" ] || fail "no binary at $bin"

umask 077
tmp=$(mktemp -d "${TMPDIR:-/tmp}/openworkplace-smoke.XXXXXX")

step "starting Postgres"
if [ -z "$(docker ps --quiet --filter "name=^${PG}\$")" ]; then
  db_started=1
  scripts/test-db.sh start >/dev/null
fi
db="smoke_$$_$(date +%s)"
owner="${db}_owner"
app="${db}_app"
password=$(python3 -I -c 'import secrets; print(secrets.token_hex(16))')
# On standard input, so the password is in no argument list.
docker exec -i "$PG" psql -q -v ON_ERROR_STOP=1 -U postgres >/dev/null <<SQL
CREATE ROLE $owner LOGIN NOSUPERUSER NOBYPASSRLS PASSWORD '$password';
CREATE ROLE $app LOGIN NOSUPERUSER NOBYPASSRLS PASSWORD '$password';
CREATE DATABASE $db OWNER $owner;
SQL
url=$(scripts/test-db.sh url)
host=${url#*@}
host=${host%/*}

# Only the settings below reach the binary.
for name in $(compgen -e | grep '^OPENWORKPLACE_' || true); do unset "$name"; done
printf 'postgres://%s:%s@%s/%s\n' "$app" "$password" "$host" "$db" >"$tmp/database-url"
printf 'postgres://%s:%s@%s/%s\n' "$owner" "$password" "$host" "$db" >"$tmp/owner-database-url"
export OPENWORKPLACE_DATABASE_URL_FILE="$tmp/database-url"
export OPENWORKPLACE_BLOB_DIR="$tmp/blobs"
export OPENWORKPLACE_HOSTNAME=mx.example.net
export RUST_LOG=info
"$bin" binding-key new "$tmp/binding.key"
export OPENWORKPLACE_BINDING_KEY_FILE="$tmp/binding.key"

# certificate NAME: a throwaway self-signed certificate and its key.
certificate() {
  openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes -days 2 \
    -subj /CN=mx.example.net -addext subjectAltName=DNS:mx.example.net,IP:127.0.0.1 \
    -addext basicConstraints=critical,CA:FALSE \
    -keyout "$tmp/$1-key.pem" -out "$tmp/$1-cert.pem" 2>"$tmp/openssl.log" ||
    fail "openssl failed: $(cat "$tmp/openssl.log")"
}
certificate first
certificate second
cp "$tmp/first-cert.pem" "$tmp/tls-cert.pem"
cp "$tmp/first-key.pem" "$tmp/tls-key.pem"
export OPENWORKPLACE_TLS_CERT_FILE="$tmp/tls-cert.pem"
export OPENWORKPLACE_TLS_KEY_FILE="$tmp/tls-key.pem"

step "migrating as the owner"
if "$bin" tenant create >"$tmp/early" 2>&1; then fail "an unmigrated database was used"; fi
has "$tmp/early" "[unsafe_database]"
OPENWORKPLACE_DATABASE_OWNER_URL_FILE="$tmp/owner-database-url" "$bin" migrate >"$tmp/migrate"
has "$tmp/migrate" "$app"
if OPENWORKPLACE_DATABASE_URL_FILE="$tmp/owner-database-url" \
  OPENWORKPLACE_SMTP_LISTEN=127.0.0.1:0 OPENWORKPLACE_APP_LISTEN=127.0.0.1:0 \
  "$bin" serve >"$tmp/as-owner" 2>&1; then
  fail "the server ran as the owner role"
fi
has "$tmp/as-owner" "[unsafe_database]"

step "starting the server"
# Port 0: the system picks free ports, which the server logs. No sender authentication, so
# that nothing asks DNS. TRACE, so that the log check below sees everything.
OPENWORKPLACE_SMTP_LISTEN=127.0.0.1:0 OPENWORKPLACE_APP_LISTEN=127.0.0.1:0 \
  OPENWORKPLACE_SMTP_AUTH=none RUST_LOG=trace "$bin" serve 2>"$tmp/server.log" &
server=$!
ports=""
for _ in $(seq 1 150); do
  ports=$(sed -n 's/.* listening smtp=\([^ ]*\) app=\([^ ]*\).*/\1 \2/p' "$tmp/server.log")
  [ -n "$ports" ] && break
  kill -0 "$server" 2>/dev/null || fail "the server exited during start"
  sleep 0.2
done
[ -n "$ports" ] || fail "the server did not start listening"
smtp=${ports% *}
http=${ports#* }
has "$tmp/server.log" "SMTP offers STARTTLS"
curl -fsS --noproxy '*' --max-time 10 "http://$http/livez" >/dev/null || fail "/livez failed"
curl -fsS --noproxy '*' --max-time 10 "http://$http/readyz" >"$tmp/readyz" || fail "/readyz failed"
has "$tmp/readyz" '"database":true'
has "$tmp/readyz" '"blobs":true'
has "$tmp/readyz" '"isolation":true'
has "$tmp/readyz" '"starttls":true'

# The client of both checks: STARTTLS, trusting one certificate and nothing else.
cat >"$tmp/starttls.py" <<'PY'
import smtplib, ssl

def secure(smtp, certificate):
    context = ssl.create_default_context(cafile=certificate)
    assert context.verify_mode == ssl.CERT_REQUIRED and context.check_hostname
    assert context.cert_store_stats()["x509"] <= 1, "more than one certificate is trusted"
    smtp.ehlo()
    assert smtp.has_extn("starttls"), "STARTTLS is not offered"
    smtp.starttls(context=context)
    assert smtp.sock.version() in ("TLSv1.2", "TLSv1.3"), smtp.sock.version()
    smtp.ehlo()
    assert not smtp.has_extn("starttls"), "STARTTLS is offered inside TLS"
PY
cat >"$tmp/handshake.py" <<'PY'
import pathlib, smtplib, ssl, sys

sys.path.append(str(pathlib.Path(__file__).parent))
from starttls import secure

address, certificate = sys.argv[1:]
host, port = address.rsplit(":", 1)
try:
    with smtplib.SMTP(host, int(port), local_hostname="client.example.com", timeout=30) as smtp:
        secure(smtp, certificate)
except ssl.SSLCertVerificationError:
    sys.exit(3)
PY
# handshake NAME: the status of a STARTTLS that trusts only that certificate; 3 if the
# server's does not verify against it.
handshake() {
  local status=0
  python3 -I "$tmp/handshake.py" "$smtp" "$tmp/$1-cert.pem" || status=$?
  echo "$status"
}

step "STARTTLS verifies against the certificate, and no other"
[ "$(handshake first)" = 0 ] || fail "STARTTLS failed"
[ "$(handshake second)" = 3 ] || fail "another certificate was accepted"

step "a new certificate is taken on SIGHUP, without a restart"
cp "$tmp/second-key.pem" "$tmp/tls-key.pem"
cp "$tmp/second-cert.pem" "$tmp/tls-cert.pem"
kill -HUP "$server"
for _ in $(seq 1 100); do
  grep -qF "TLS certificate reloaded" "$tmp/server.log" && break
  sleep 0.1
done
has "$tmp/server.log" "TLS certificate reloaded"
[ "$(handshake second)" = 0 ] || fail "the new certificate is not served"
[ "$(handshake first)" = 3 ] || fail "the old certificate is still served"

step "creating tenant, account, address and identity"
tenant=$("$bin" tenant create)
account=$("$bin" account create --tenant "$tenant")
"$bin" address add --account "$account" bob@example.com >/dev/null
did=$("$bin" trial new "$tmp/trial")
"$bin" trial new "$tmp/foreign" >/dev/null
"$bin" identity bind --account "$account" --did "$did" --log "$tmp/trial/log.json" >/dev/null
device="$tmp/trial/device.key"

# refused CODE FILE: registering the file fails with that error code.
refused() {
  if "$bin" device add --account "$account" "$2" >"$tmp/refused" 2>&1; then
    fail "$(basename "$2") was registered"
  fi
  has "$tmp/refused" "[$1]"
}

step "DKIM keys are made, sealed, and published by the record generator"
"$bin" outbound-key new "$tmp/outbound.key"
OPENWORKPLACE_OUTBOUND_KEY_FILE="$tmp/outbound.key" \
  "$bin" dkim generate --tenant "$tenant" example.com >"$tmp/dkim"
has "$tmp/dkim" "openworkplace-r1._domainkey.example.com."
has "$tmp/dkim" "openworkplace-e1._domainkey.example.com."
"$bin" dns records example.com >"$tmp/records"
has "$tmp/records" "openworkplace-r1._domainkey"
has "$tmp/records" "k=ed25519"
if OPENWORKPLACE_OUTBOUND_KEY_FILE="$tmp/outbound.key" \
  "$bin" dkim generate --tenant "$tenant" example.com >"$tmp/refused" 2>&1; then
  fail "a domain got a second set of keys"
fi
has "$tmp/refused" "[key_exists]"

step "unsigned and foreign keys are refused"
python3 -I - "$tmp/trial/record.json" "$tmp/unsigned.json" <<'PY'
import json, pathlib, sys

record = json.loads(pathlib.Path(sys.argv[1]).read_text())
del record["sig"]
pathlib.Path(sys.argv[2]).write_text(json.dumps(record))
PY
refused refused "$tmp/unsigned.json"
has "$tmp/refused" "unsigned"
refused refused "$tmp/foreign/record.json"
has "$tmp/refused" "another identity"
# A bare device key, which the server once took, is not a record.
refused file "$device"
if "$bin" identity show --account "$account" >"$tmp/keys" 2>&1; then
  fail "the account has a recipient before any record: $(cat "$tmp/keys")"
fi
has "$tmp/keys" "[no_recipient_key]"

"$bin" device add --account "$account" "$tmp/trial/record.json" >/dev/null
"$bin" identity show --account "$account" >"$tmp/keys"
has "$tmp/keys" "trial-device"

random() { python3 -I -c 'import secrets; print(secrets.token_hex(12))'; }
canary="owcanary$(random)"
token="owpixel$(random)"
pixel_host=pixel.tracker.example
pixel="https://$pixel_host/o/$token.gif"

step "sending a message over SMTP with STARTTLS"
cat >"$tmp/send.py" <<'PY'
import pathlib, smtplib, sys
from email.message import EmailMessage
from email.utils import formatdate, make_msgid

sys.path.append(str(pathlib.Path(__file__).parent))
from starttls import secure

address, certificate, canary, pixel = sys.argv[1:]
host, port = address.rsplit(":", 1)
message = EmailMessage()
message["From"] = "Smoke Sender <sender@sender.example>"
message["To"] = "bob@example.com"
message["Subject"] = f"Subject {canary}"
message["Date"] = formatdate()
message["Message-ID"] = make_msgid(domain="sender.example")
# 7bit keeps the canary unbroken in the raw message, so a stored plaintext would show it.
message.set_content(f"Plain body {canary}\n", cte="7bit")
message.add_alternative(
    f'<p>Body {canary}</p>\n'
    f'<img src="{pixel}" width="1" height="1">\n'
    '<p><a href="https://www.example.org/page">our site</a></p>\n',
    subtype="html", cte="7bit",
)
assert message.as_bytes().count(canary.encode()) == 3
with smtplib.SMTP(host, int(port), local_hostname="client.example.com", timeout=30) as smtp:
    secure(smtp, certificate)
    try:
        smtp.send_message(message)
    except smtplib.SMTPRecipientsRefused as refused:
        codes = sorted({code for code, _ in refused.recipients.values()})
        sys.exit(f"refused {codes}")
PY
send() { python3 -I "$tmp/send.py" "$smtp" "$tmp/second-cert.pem" "$canary" "$pixel"; }
send || fail "the message was not accepted"

step "reading it back with the device key"
"$bin" mail list --account "$account" --device "$device" >"$tmp/list"
[ "$(wc -l <"$tmp/list" | tr -d ' ')" = 1 ] || fail "expected one message: $(cat "$tmp/list")"
has "$tmp/list" "Subject $canary"
has "$tmp/list" "sender@sender.example"
id=$(cut -f1 "$tmp/list")
"$bin" mail show "$id" --account "$account" --device "$device" \
  --html "$tmp/safe.html" >"$tmp/show"
grep -q "^From: .*sender@sender\.example" "$tmp/show" || fail "the sender is not shown"
grep -q "^Subject: .*$canary" "$tmp/show" || fail "the subject is not shown"
grep -q "^| Body $canary" "$tmp/show" || fail "the body is not shown: $(cat "$tmp/show")"
has "$tmp/show" "Blocked remote content: 1 (nothing was loaded)"
grep -F -- "[image] $pixel" "$tmp/show" | grep -q "TRACKING PIXEL.*tiny-size" ||
  fail "the pixel is not listed as a blocked tracking pixel: $(cat "$tmp/show")"
has "$tmp/safe.html" "$canary"
for remote in "http:" "https:" 'src="//' "$pixel_host" "$token" "www.example.org"; do
  if grep -qiF -- "$remote" "$tmp/safe.html"; then fail "the safe HTML holds '$remote'"; fi
done

step "another device cannot read it"
"$bin" device new "$tmp/stranger.key" >/dev/null
if "$bin" mail show "$id" --account "$account" --device "$tmp/stranger.key" \
  >"$tmp/stranger" 2>&1; then
  fail "an unregistered device opened the message"
fi
if grep -qF -- "$canary" "$tmp/stranger"; then fail "the refusal shows content"; fi

step "revoking the device: new mail is deferred"
cp "$tmp/trial/log.json" "$tmp/before-revocation.json"
"$bin" trial revoke "$tmp/trial"
"$bin" identity update --account "$account" --log "$tmp/trial/log.json" >/dev/null
if send 2>"$tmp/deferred"; then fail "mail was accepted for a revoked device"; fi
has "$tmp/deferred" "refused [451]"
if "$bin" identity update --account "$account" --log "$tmp/before-revocation.json" \
  >"$tmp/refused" 2>&1; then
  fail "an older key log replaced the newer one"
fi
has "$tmp/refused" "older"
refused refused "$tmp/trial/record.json"
"$bin" mail list --account "$account" --device "$device" >"$tmp/list"
[ "$(wc -l <"$tmp/list" | tr -d ' ')" = 1 ] || fail "expected still one message"

step "a shared mailbox: mail to support@ is sealed once, read by members, deferred for a rekey"
# Creating and reading one takes a signed-in identity's own signatures and keys, so this
# part is the test that plays the browsers, against a server of its own: mail to support@
# has one wrap for each object and opens for its creator and members, waits while a new
# key is due, and its canary is in no table, blob or log line.
shared=shared::a_shared_mailbox_takes_mail_gains_and_loses_members
OPENWORKPLACE_TEST_DATABASE_URL="$url" cargo test --quiet -p openworkplace-server \
  --features embedded-hub --test web "$shared" -- --exact >"$tmp/shared" 2>&1 ||
  fail "the shared mailbox test failed: $(cat "$tmp/shared")"
has "$tmp/shared" "1 passed"

step "the organisation commands refuse a tenant without one"
if "$bin" org show --tenant "$tenant" >"$tmp/refused" 2>&1; then
  fail "a tenant has an organisation it was never given"
fi
has "$tmp/refused" "[not_found]"

step "stopping the server"
kill -TERM "$server"
for _ in $(seq 1 400); do kill -0 "$server" 2>/dev/null || break; sleep 0.1; done
if kill -0 "$server" 2>/dev/null; then fail "the server ignored SIGTERM"; fi
stopped=0
wait "$server" || stopped=$?
server=""
[ "$stopped" -eq 0 ] || fail "the server exited with $stopped"
has "$tmp/server.log" "stopped"

step "the runtime role sees no row without naming a tenant"
count() { docker exec "$PG" psql -qtA -v ON_ERROR_STOP=1 -U postgres -d "$db" -c "$1"; }
[ "$(count 'SELECT count(*) FROM message')" = 1 ] || fail "expected one stored message"
[ "$(count "SET ROLE $app; SELECT count(*) FROM message")" = 0 ] ||
  fail "the runtime role sees mail without a tenant"

step "searching the database, the blobs and the log for plaintext"
docker exec "$PG" pg_dump -U postgres "$db" >"$tmp/dump.sql"
for key in first second; do
  if grep -qF -- "$(sed -n 2p "$tmp/$key-key.pem")" "$tmp/server.log"; then
    fail "the log holds a TLS private key"
  fi
done
secret=$(sed 's/.*://' "$device")
binding=$(cat "$tmp/binding.key")
python3 -I - "$tmp/dump.sql" "$tmp/blobs" "$tmp/server.log" "$canary" "$token" "$pixel_host" \
  "$secret" "$binding" <<'PY'
import base64, gzip, pathlib, re, shutil, subprocess, sys, zlib

dump, blobs, log, *words = sys.argv[1:]
needles = [w.lower().encode() for w in words]

try:
    from compression import zstd  # Python 3.14

    def unzstd(data):
        return zstd.ZstdDecompressor().decompress(data, 1 << 26)
except ImportError:
    tool = shutil.which("zstd")

    def unzstd(data):
        return subprocess.run([tool, "-dcq"], input=data, capture_output=True).stdout

    if not tool:
        unzstd = None

def forms(needle):
    yield needle
    yield needle.hex().encode()
    yield needle.decode().encode("utf-16-le")

def base64_forms(word):
    # The part of the encoding that does not depend on the neighbours, at each alignment.
    for shift, start in ((0, 0), (1, 2), (2, 3)):
        data = bytes(shift) + word.encode()
        yield base64.b64encode(data)[start : len(data) * 8 // 6]

def decompressed(data):
    streams = [
        (rb"\x1f\x8b\x08", lambda d: zlib.decompressobj(31).decompress(d, 1 << 26)),
        (rb"\x78[\x01\x5e\x9c\xda]", lambda d: zlib.decompressobj().decompress(d, 1 << 26)),
    ]
    if unzstd:
        streams.append((rb"\x28\xb5\x2f\xfd", unzstd))
    for magic, open_stream in streams:
        for match in re.finditer(magic, data):
            try:
                out = open_stream(data[match.start() :])
            except Exception:  # Random bytes that look like a header.
                continue
            if out:
                yield out

def found(data, depth=0):
    lower = data.lower()
    if any(f in lower for n in needles for f in forms(n)):
        return True
    if any(f in data for w in words for f in base64_forms(w)):
        return True
    return depth < 2 and any(found(d, depth + 1) for d in decompressed(data))

def hex_values(text):
    # bytea columns appear in a dump as \x and hex digits.
    for match in re.finditer(rb"\\x((?:[0-9a-f]{2})+)", text):
        yield bytes.fromhex(match.group(1).decode())

def leaks(name, data):
    out = [name] if found(data) else []
    out += [f"{name}, a bytea value" for value in hex_values(data) if found(value)]
    return out

# The search must be able to find what it looks for, or its silence means nothing.
secret_text = b"before " + words[0].encode() + b" after"
planted = {
    "plain": secret_text,
    "base64": base64.b64encode(b"xx" + secret_text),
    "gzip": gzip.compress(secret_text),
    "bytea": b"\\\\x" + secret_text.hex().encode(),
    "compressed bytea": b"\\\\x" + (b"head" + zlib.compress(secret_text)).hex().encode(),
}
if unzstd:
    try:
        from compression import zstd

        planted["zstd"] = zstd.compress(secret_text)
    except ImportError:
        planted["zstd"] = subprocess.run(
            [shutil.which("zstd"), "-cq"], input=secret_text, capture_output=True, check=True
        ).stdout
else:
    print("smoke: note: no zstd here, so zstd streams are not searched")
for name, data in planted.items():
    if not leaks(name, data):
        sys.exit(f"smoke: the leak search misses the {name} form")

database = pathlib.Path(dump).read_bytes()
rows = re.search(rb"COPY public\.message [^\n]*\n(?!\\\.)", database)
if not rows or not list(hex_values(database)):
    sys.exit("smoke: the dump holds no message, so searching it proves nothing")
files = [p for p in pathlib.Path(blobs).rglob("*") if p.is_file()]
if not files:
    sys.exit("smoke: the blob directory is empty, so searching it proves nothing")

hits = leaks("database dump", database)
for path in files:
    hits += leaks(f"blob {path.name}", path.read_bytes())
    if any(n in str(path).lower().encode() for n in needles):
        hits.append(f"blob name {path.name}")
hits += leaks("server log", pathlib.Path(log).read_bytes())
if hits:
    sys.exit("smoke: plaintext found in: " + "; ".join(sorted(set(hits))))
print(f"smoke: no plaintext in the dump ({len(database)} bytes), {len(files)} blob(s) or the log")
PY
