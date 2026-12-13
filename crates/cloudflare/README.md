# cloudflare

The Cloudflare port of `crates/server`: a Worker routed at
`andrewyao.app/seek/ws/*` and `andrewyao.app/seek/rooms`, with one Durable
Object per room and one `Directory` object holding the room list. The client
is served as static files by the andrewyao.app site.
The shell itself is `lightrooms::worker`, from the lightrender repo; this
crate exports its two objects and the URL prefix.

A room lives in the object's memory from its first join until its last
player leaves, or until it has had no socket for 15 seconds, the same rules
as the tokio server, so a reload resumes the round. Before a room starts it
claims a slot from the directory, which grants at most
`game::rooms::MAX_ROOMS`; past that the socket gets the `Full` frame. Rooms
report their summary when it changes and every 10 seconds, and the directory
drops one it has not heard from in 30 seconds. Nothing is stored. The objects
are SQLite-backed only because that is the recommended backend and the one the
free plan allows.

A socket that stops reading is dropped once its unsent bytes
(`bufferedAmount`) pass 256 KiB, the stand-in for the tokio server's
64-frame queue. That count only starts to grow once the buffers between
the object and the client are full. Under `wrangler dev` about 1 MB went
downstream first, which at snapshot rate (about 1 KB/s) is many minutes, so
expect a stalled client to be dropped much later than on the tokio server.

`scripts/deploy-web.sh` builds the client into that site's `public/seek` and
deploys this Worker. `wrangler dev` here runs it locally at
`ws://localhost:8787/seek/ws/{room}`, with the list at
`http://localhost:8787/seek/rooms`.

Both build through `worker-build --release` (see `wrangler.toml`). Install it
once from the repo root, at the version that matches the `worker` crate:

```sh
cargo install worker-build --version 0.9.0 --locked --root .tools
```

The deploy script puts `.tools/bin` on `PATH`. For `wrangler dev` you have to
do that yourself:

```sh
PATH="$PWD/../../.tools/bin:$PATH" npx wrangler@^4.168 dev
```
