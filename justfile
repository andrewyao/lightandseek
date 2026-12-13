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

# Build against ../lightrender instead of the pinned rev (not committed).
link:
    mkdir -p .cargo
    printf '[patch."https://github.com/andrewyao/lightrender"]\nlightrender = { path = "../lightrender/crates/lightrender" }\nlightrooms = { path = "../lightrender/crates/lightrooms" }\nlightmath = { path = "../lightrender/crates/lightmath" }\nlightaudio = { path = "../lightrender/crates/lightaudio" }\n' > .cargo/config.toml

# Back to the pinned rev.
unlink:
    rm -f .cargo/config.toml
