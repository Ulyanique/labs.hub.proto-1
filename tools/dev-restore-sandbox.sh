#!/usr/bin/env bash
# Dev-only helper for the Arena agent sandbox (NOT used by the app,
# start.ps1/build.ps1 or CI): the sandbox wipes /tmp and sometimes
# /home/user between sessions, taking the locally-extracted Rust
# toolchain and the offline test harness with it. This script
# recreates both:
#   - Rust 1.97 from the PyPI arena-rust-toolchain wheels -> /tmp/rustroot
#   - /home/user/harness2: vendored serde stack (codeload tarballs)
#     + signature-only stubs for ureq/egui/tiny-http, so
#     `cargo test --offline --lib` type-checks and runs the
#     non-GUI modules of the crate.
# Idempotent: existing pieces are kept.
set -euo pipefail

HARNESS=/home/user/harness2

if [ ! -x /tmp/rustroot/prefix/bin/cargo ]; then
  echo "== toolchain: downloading wheels =="
  python3 -m pip download arena-rust-toolchain arena-rust-toolchain-data1 \
    arena-rust-toolchain-data2 arena-rust-toolchain-data3 \
    -d /tmp/dl --no-deps -q
  python3 - <<'PY'
import zipfile, pathlib
out = pathlib.Path('/tmp/tsx')
for whl in sorted(pathlib.Path('/tmp/dl').glob('*data*.whl')):
    with zipfile.ZipFile(whl) as z:
        z.extractall(out)
print('wheels extracted')
PY
  cat /tmp/tsx/arena_rust_toolchain_data1/part_1 \
      /tmp/tsx/arena_rust_toolchain_data2/part_2 \
      /tmp/tsx/arena_rust_toolchain_data3/part_3 > /tmp/rust.tar.zst
  python3 -c "import zstandard" 2>/dev/null ||
    python3 -m pip install -q --break-system-packages zstandard
  python3 - <<'PY'
import zstandard, tarfile, pathlib
src = pathlib.Path('/tmp/rust.tar.zst')
dst = pathlib.Path('/tmp/rustroot'); dst.mkdir(exist_ok=True)
with src.open('rb') as f:
    dctx = zstandard.ZstdDecompressor()
    with dctx.stream_reader(f) as r:
        with tarfile.open(fileobj=r, mode='r|') as tar:
            tar.extractall(dst)
print('toolchain extracted')
PY
fi
export PATH=/tmp/rustroot/prefix/bin:$PATH
rustc --version

mkdir -p "$HARNESS/vendor" "$HARNESS/src" \
  "$HARNESS/ureq-stub/src" "$HARNESS/egui-stub/src" "$HARNESS/tiny-http-stub/src"

if [ ! -d "$HARNESS/vendor/serde-1.0.221" ]; then
  echo "== harness: vendoring crates from codeload =="
  cd "$HARNESS/vendor"
  for u in "serde-rs/serde v1.0.221" "serde-rs/json v1.0.145" \
           "dtolnay/proc-macro2 1.0.95" "dtolnay/quote 1.0.40" \
           "dtolnay/syn 2.0.106" "dtolnay/unicode-ident 1.0.19" \
           "dtolnay/itoa 1.0.15" "dtolnay/ryu 1.0.20" \
           "BurntSushi/memchr 2.7.5" "rust-lang/libc 0.2.169"; do
    set -- $u
    curl -sL "https://codeload.github.com/$1/tar.gz/refs/tags/$2" \
      -o "$(basename "$1")-$2.tar.gz"
    python3 -c "import tarfile,sys; tarfile.open(sys.argv[1],'r:gz').extractall('.')" \
      "$(basename "$1")-$2.tar.gz"
    rm "$(basename "$1")-$2.tar.gz"
  done
  cd - >/dev/null
fi

python3 - <<'PY'
import pathlib
# serde_derive uses workspace-inherited deps; make them explicit.
p = pathlib.Path('/home/user/harness2/vendor/serde-1.0.221/serde_derive/Cargo.toml')
t = p.read_text()
t = t.replace('proc-macro2 = { workspace = true, features =', 'proc-macro2 = { version = "1", features =')
t = t.replace('quote = { workspace = true, features =', 'quote = { version = "1", features =')
t = t.replace('syn = { workspace = true, features =', 'syn = { version = "2", features =')
p.write_text(t)
print('serde_derive patched (idempotent)')
PY

cat > "$HARNESS/ureq-stub/Cargo.toml" <<'EOF'
[package]
name = "ureq"
version = "2.12.1"
edition = "2021"

[features]
json = []

[dependencies]
serde = "1"
EOF
cat > "$HARNESS/ureq-stub/src/lib.rs" <<'EOF'
//! Offline ureq stub: only the API surface github.rs uses.
//! Tests never touch the network; call() always errors.
use std::io::Read;
use std::time::Duration;

pub struct Request {
    _url: String,
}

#[derive(Debug)]
pub struct Response {
    status: u16,
}

#[derive(Debug)]
pub enum Error {
    Status(u16, Response),
    Transport(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Status(code, _) => write!(f, "http {code}"),
            Error::Transport(m) => write!(f, "{m}"),
        }
    }
}

impl std::error::Error for Error {}

pub fn get(url: &str) -> Request {
    Request {
        _url: url.to_string(),
    }
}

pub fn patch(url: &str) -> Request {
    Request {
        _url: url.to_string(),
    }
}

pub fn post(url: &str) -> Request {
    Request {
        _url: url.to_string(),
    }
}

impl Request {
    pub fn set(self, _key: &str, _value: &str) -> Self {
        self
    }
    pub fn timeout(self, _d: Duration) -> Self {
        self
    }
    pub fn call(self) -> Result<Response, Error> {
        Err(Error::Transport("offline stub".into()))
    }
    pub fn send_json<T: serde::Serialize>(self, _data: T) -> Result<Response, Error> {
        Err(Error::Transport("offline stub".into()))
    }
}

impl Response {
    pub fn header(&self, _name: &str) -> Option<&str> {
        None
    }
    pub fn status(&self) -> u16 {
        self.status
    }
    pub fn into_json<T: serde::de::DeserializeOwned>(self) -> std::io::Result<T> {
        Err(std::io::Error::new(
            std::io::ErrorKind::Other,
            "offline stub",
        ))
    }
    pub fn into_reader(self) -> Box<dyn Read> {
        Box::new(std::io::empty())
    }
}
EOF
cat > "$HARNESS/egui-stub/Cargo.toml" <<'EOF'
[package]
name = "egui"
version = "0.29.0"
edition = "2021"
EOF
cat > "$HARNESS/egui-stub/src/lib.rs" <<'EOF'
//! Offline egui stub: runner.rs only clones a Context and pokes
//! request_repaint() when log lines arrive.
#[derive(Clone, Default)]
pub struct Context;

impl Context {
    pub fn request_repaint(&self) {}
}
EOF
cat > "$HARNESS/tiny-http-stub/Cargo.toml" <<'EOF'
[package]
name = "tiny-http"
version = "0.12.0"
edition = "2021"
EOF
cat > "$HARNESS/tiny-http-stub/src/lib.rs" <<'EOF'
//! Offline tiny_http stub: only the API surface static_server.rs uses.
use std::fs::File;
use std::net::ToSocketAddrs;
use std::time::Duration;

pub struct Server;
pub struct Request;
pub struct Response;
pub struct Header;

impl Server {
    pub fn http<A: ToSocketAddrs>(
        _addr: A,
    ) -> Result<Server, Box<dyn std::error::Error + Send + Sync>> {
        Err("offline stub".into())
    }
    pub fn recv_timeout(
        &self,
        _timeout: Duration,
    ) -> Result<Option<Request>, std::io::Error> {
        Ok(None)
    }
}

impl Request {
    pub fn url(&self) -> &str {
        "/"
    }
    pub fn respond(self, _resp: Response) -> std::io::Result<()> {
        Ok(())
    }
}

impl Response {
    pub fn from_file(_file: File) -> Response {
        Response
    }
    pub fn from_string(_s: &str) -> Response {
        Response
    }
    pub fn with_header(self, _h: Header) -> Response {
        self
    }
    pub fn with_status_code(self, _code: u16) -> Response {
        self
    }
}

impl Header {
    pub fn from_bytes(_key: &[u8], _value: &[u8]) -> Result<Header, ()> {
        Ok(Header)
    }
}
EOF
cat > "$HARNESS/Cargo.toml" <<'EOF'
[package]
name = "harness2"
version = "0.0.0"
edition = "2021"

[workspace]

[lib]
path = "src/lib.rs"

[dependencies]
serde = { version = "1", features = ["derive"] }
serde_json = "1"
ureq = { path = "ureq-stub", features = ["json"] }
egui = { path = "egui-stub" }
tiny-http = { path = "tiny-http-stub" }

[patch.crates-io]
serde = { path = "vendor/serde-1.0.221/serde" }
serde_core = { path = "vendor/serde-1.0.221/serde_core" }
serde_derive = { path = "vendor/serde-1.0.221/serde_derive" }
serde_json = { path = "vendor/json-1.0.145" }
proc-macro2 = { path = "vendor/proc-macro2-1.0.95" }
quote = { path = "vendor/quote-1.0.40" }
syn = { path = "vendor/syn-2.0.106" }
unicode-ident = { path = "vendor/unicode-ident-1.0.19" }
itoa = { path = "vendor/itoa-1.0.15" }
ryu = { path = "vendor/ryu-1.0.20" }
memchr = { path = "vendor/memchr-2.7.5" }
libc = { path = "vendor/libc-0.2.169" }
EOF
cat > "$HARNESS/src/lib.rs" <<'EOF'
#[path = "/home/user/labs.hub.proto-1/src/util.rs"]
pub mod util;
#[path = "/home/user/labs.hub.proto-1/src/config.rs"]
pub mod config;
#[path = "/home/user/labs.hub.proto-1/src/git.rs"]
pub mod git;
#[path = "/home/user/labs.hub.proto-1/src/project.rs"]
pub mod project;
#[path = "/home/user/labs.hub.proto-1/src/github.rs"]
pub mod github;
#[path = "/home/user/labs.hub.proto-1/src/logic.rs"]
pub mod logic;
#[path = "/home/user/labs.hub.proto-1/src/msg.rs"]
pub mod msg;
#[path = "/home/user/labs.hub.proto-1/src/runner.rs"]
pub mod runner;
#[path = "/home/user/labs.hub.proto-1/src/self_update.rs"]
pub mod self_update;
#[path = "/home/user/labs.hub.proto-1/src/static_server.rs"]
pub mod static_server;
EOF

echo "== smoke: cargo test (offline) =="
cd "$HARNESS" && cargo test --offline --lib 2>&1 | grep -E "test result" | head -3
echo "sandbox ready"
