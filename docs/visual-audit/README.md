# LightAndSeek visual audit · 29 December 2026

[Compare the two City renders](compare.html) or open [before](city-base.png) and [after](city-after.png). Both use the same seed (11), poses, rifle aim and 960 × 600 follow camera from the client’s `scenes` example.

## Priorities

The City follow camera gives the clearest view of the gap between pool stones. The fix only changes how the client draws them.

| Priority | Area and evidence | Recommendation | Impact | Effort | GPU cost |
| --- | --- | --- | --- | --- | --- |
| 1 | City, pool at lower left. A quarter turn in `scenery::pool` set the long axis of each curb stone across the waterline. | Align stones with the tangent and vary top heights by a few millimetres to keep overlapping faces apart. Done. | High by springs | Low | Same geometry count |
| 2 | Kitchen, left cabinet in `scene-kitchen-follow.png`. The wood pattern stretches across the close face. | Check the cabinet material and room scale in `draw::environment` against the tile floor before changing either. Deferred. | Local to Kitchen | Medium | Unmeasured |

The regression test checks that each stone’s long axis follows the tangent of the pool. The water, collision shapes and gameplay stay unchanged. The same drawing code handles Arena, Carnival and Sydney.

## Measurements

Apple M4 Pro, Metal, release build at 1920 × 1080. The City follow view drew 153,739 triangles both before and after. Frame times include readback. Two 300-frame runs gave medians of 4.57 and 4.57 ms before and 4.44 and 4.25 ms after. During the CPU-intensive world tests, post-change medians reached 9.07 and 7.40 ms. The spread makes a speedup claim unwarranted.

In headless Chrome at 1280 × 720, a moving City round with three bots averaged 16.67 ms between animation frames over 600 intervals (median 16.7 ms, p95 16.8 ms). This measures browser pacing on this machine only.

To regenerate the current City view, run `mkdir -p target/city` followed by `cargo run --release -p client --example scenes -- target/city city`.
