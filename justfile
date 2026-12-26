# Every gate a commit must pass.
check: test clippy wasm web

test:
    cargo test --workspace

clippy:
    cargo clippy --workspace --all-targets -- -D warnings

wasm:
    cargo check -p game -p art -p client -p cloudflare --target wasm32-unknown-unknown

web:
    cd crates/client && trunk build

serve:
    cd crates/client && trunk build --release && cd ../.. && cargo run -p server

# Build against ../lightrender and ../lightglts instead of the pinned revs (not committed).
link:
    mkdir -p .cargo
    printf '[patch."https://github.com/andrewyao/lightrender"]\nlightrender = { path = "../lightrender/crates/lightrender" }\nlightmath = { path = "../lightrender/crates/lightmath" }\nlightaudio = { path = "../lightrender/crates/lightaudio" }\n[patch."https://github.com/andrewyao/lightglts"]\nlightcity = { path = "../lightglts/crates/lightcity" }\ncityart = { path = "../lightglts/crates/cityart" }\n' > .cargo/config.toml

# Back to the pinned revs.
unlink:
    rm -f .cargo/config.toml
