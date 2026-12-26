# You are standing in two places

You are the seeker, and a hider breaks cover on the far side of a hedge. You press W. On your screen you are already running. In the room, the program on a server that decides who gets caught, you are still standing there. It has not heard about the key yet.

lightandseek is a multiplayer hide-and-seek game written in Rust. The browser runs a WebAssembly client. On Cloudflare each room is a [Durable Object](https://github.com/andrewyao/lightandseek/blob/d96f39489f8f2a37c0317254c527f2fe8e7f9ab0/crates/cloudflare/src/lib.rs#L18 "pub struct Room(RoomObject"), which is a single running instance that every player in that room talks to. The room owns every position. This post is about hiding the time it takes to ask it.

![The explainer: the park as the browser draws it, the messages on the network, and the room's own version in chalk](explainer.png)

There is an interactive version in [explainer.html](explainer.html). GitHub shows that file as source, so download it and open it in a browser. You can walk around in both places at once, change the delay, and stall the network.

## Moving before you are told to

Twenty times a second the client turns your keys into one [numbered input](https://github.com/andrewyao/lightandseek/blob/d96f39489f8f2a37c0317254c527f2fe8e7f9ab0/crates/game/src/model.rs#L231 "pub struct Input {"): a direction, a heading, and whether you jumped or shot. It applies the input to your avatar at once, sends it, and keeps a copy.

The room uses at most one input per player per tick. Then it sends each player a snapshot, which lists where everyone is and the number of the last input it used from you. That number is the acknowledgement.

When a snapshot arrives, the client does this:

```rust
while self.pending.front().is_some_and(|i| i.tick <= ack) {
    self.pending.pop_front();
}
// ...
for input in &self.pending {
    body = match speed {
        Some(speed) => physics::step(body, input, speed, &round.world),
        None => physics::fall(body, &round.world),
    };
}
```

It [drops the inputs the room has used](https://github.com/andrewyao/lightandseek/blob/d96f39489f8f2a37c0317254c527f2fe8e7f9ab0/crates/game/src/replica.rs#L392 "while self.pending.front().is_some_and("), starts from the room's position, and [replays the rest](https://github.com/andrewyao/lightandseek/blob/d96f39489f8f2a37c0317254c527f2fe8e7f9ab0/crates/game/src/replica.rs#L413 "for input in &self.pending {"). This works because `physics::step` is [one function](https://github.com/andrewyao/lightandseek/blob/d96f39489f8f2a37c0317254c527f2fe8e7f9ab0/crates/game/src/physics.rs#L74 "pub fn step(body: Body") in one crate, compiled into both the client and the room. A test runs the two halves against each other with 100 ms of delay and checks that the [prediction equals the server's result](https://github.com/andrewyao/lightandseek/blob/d96f39489f8f2a37c0317254c527f2fe8e7f9ab0/crates/game/tests/replica.rs#L143 "fn prediction_matches_the_server_exactly_under_100_ms_latency"), with no tolerance.

## Leaving pieces out

For the explainer I ported this logic to JavaScript and gave it switches. With 100 ms of delay each way, 20 key presses gave these numbers:

- As shipped, the median time from key to movement is 25 ms. That is the wait for the client's next 50 ms tick.
- With no prediction it is 259 ms.
- With prediction but no replay it is 25 ms again, but snapshots throw you backwards 80 times, 0.22 m each.

The replay does nothing for speed. It stops each snapshot from putting you back where you were a quarter of a second ago.

Other players need a different answer, because the client can't predict what they will press. It draws them [100 ms late](https://github.com/andrewyao/lightandseek/blob/d96f39489f8f2a37c0317254c527f2fe8e7f9ab0/crates/game/src/replica.rs#L34 "const INTERP_MS: f64") and slides them between two snapshots it already has. Without that, a running hider moves in jumps of 0.20 m. With it, the largest jump in a frame is 0.06 m.

Your own avatar doesn't get that treatment. The prediction moves 20 times a second and the renderer draws it as it is, so you travel in steps of 0.22 m. The animation code [knows about it](https://github.com/andrewyao/lightandseek/blob/d96f39489f8f2a37c0317254c527f2fe8e7f9ab0/crates/client/src/gait.rs#L17 "/// Speed smoothing, applied twice. Your own avatar moves in 50 ms jumps") and smooths your speed so that your legs don't stutter. Your position is not smoothed.

## The room does not see your screen

All this puts you slightly in the future and everyone else slightly in the past. The room judges a catch with [its own positions](https://github.com/andrewyao/lightandseek/blob/d96f39489f8f2a37c0317254c527f2fe8e7f9ab0/crates/game/src/authority.rs#L1114 ".find(|k| can_catch(k.body, a.state.body"), and there is no step that winds the hider back to where you saw them.

A hider runs at 4 m/s. With 100 ms of delay plus the 100 ms the client adds, they are about 0.8 m further along than your screen shows. The seeker's [reach is 2 m](https://github.com/andrewyao/lightandseek/blob/d96f39489f8f2a37c0317254c527f2fe8e7f9ab0/crates/game/src/rules.rs#L26 "pub const CATCH_DIST: f32"), so the difference is a good part of a catch.

## What a stall leaves behind

A steady delay is the easy case. The more interesting one is a network that stops for a moment. The room can't wait, so it has a rule for having nothing to read:

```rust
fn next(&mut self) -> Input {
    match self.queue.pop_front() {
        Some(i) => {
            self.last = i;
            i
        }
        None => Input {
            jump: false,
            ..self.last
        },
    }
}
```

It [repeats your last input](https://github.com/andrewyao/lightandseek/blob/d96f39489f8f2a37c0317254c527f2fe8e7f9ab0/crates/game/src/authority.rs#L244 "/// A repeat of `last` never jumps"), minus the jump. If you were walking, you keep walking. Then the stall ends and all the held inputs land together. The room's queue [holds four](https://github.com/andrewyao/lightandseek/blob/d96f39489f8f2a37c0317254c527f2fe8e7f9ab0/crates/game/src/authority.rs#L38 "const MAX_QUEUED: usize") and drops the oldest beyond that.

I stalled the port for half a second in the middle of a walk. The room repeated nine inputs and dropped six, and the client had to move the player by up to 1.32 m to agree with it.

What happens afterwards is easier to miss. The comment on that limit says it exists so that a burst "cannot build lag". It bounds the lag, but some stays. The client sends one input per tick and the room uses one per tick, so a queue that has filled does not drain. Five seconds after the stall, with a perfect network, three inputs were still waiting. Everything that player did reached the room's simulation 150 ms later than before.

The player can't feel this, because prediction hides it. Everyone else sees them later, and the room judges catches later. In the port it lasts until the next round, which starts with an empty queue. Real clocks don't run at exactly the same rate, so in a live game the queue would also drift. I haven't measured that.

The leftover queue has a use too. In 20 simulated walks of 30 seconds, with up to 120 ms of random delay, no walk had more than two corrections. Each was a single step, and all of them came in the first three seconds. By then the queue held enough to cover the late inputs.

## Checking the port

None of these numbers mean much if the JavaScript is only similar to the Rust. So a script writes schedules of key presses, deliveries, ticks and stalls, and runs the real `Room` and `Replica` through the same events. Over 48 schedules and 15,757 room ticks, the two never differed by more than 0.00004 in any position, heading or speed. The acknowledgements and the unconfirmed inputs matched every time.

The port covers walking, jumping, launch pads, trees, hedges and catching. It leaves out food, potions, weapons and the closing zone. The delays are simulated, too. I have not compared them with a real connection.

## My learnings

- Prediction and replay are separate decisions. Prediction gives the quick response, and replay keeps it from being undone 20 times a second.
- Sharing the movement code is what lets the test ask for equality. With two implementations, every correction would need a tolerance and a guess about what caused it.
- "Drop the oldest beyond four" limits how much lag a stall can leave. Nothing in the room removes what is below the limit.
- Prediction hides trouble from the one person who would complain about it. The size of the correction and the depth of the queue would be worth showing on a debug screen.
- A catch depends on where the room has both players, so a fair-looking miss can be an honest one. If that needed fixing, the place to do it is the room's catch test, by looking up where the hider was when the seeker saw them.
- Input that arrives late is a normal state. It deserves a rule as deliberate as the one for input that arrives on time.
