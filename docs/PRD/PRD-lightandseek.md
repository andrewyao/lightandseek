# PRD: Light & Seek, the whole game

**Status:** Describes the product as it ships
**Scope:** Everything a player meets, from opening the page to the next round: rooms, all seven modes, all twelve scenes, bots, watching and reconnecting. Leaves out running and hosting the service.
**Last updated:** 2027-01-01

## 1. Overview

Light & Seek is a multiplayer game of hide and seek played in a web browser, on a computer or a touch screen. Seekers hunt, hiders run, and each mode changes what a catch means. Three modes keep the hide and seek; four turn it into a water fight. Friends join by link, and bots fill the empty seats.

```
Name ──→ Home ──→ Room lobby ──→ Hiding ──→ Seeking ──→ Results (10 s)
           ▲          ▲             ▲                        │
           │          │             └──── next round ────────┤
           │          └──── host picks Back to lobby ────────┤
           └─────────────── Leave room ──────────────────────┘
```

| Who | What they can do |
|---|---|
| Host | The first person in the room. Chooses the settings, starts rounds and ends them |
| Guest | Plays, sits out, watches and invites others |
| Bot | Fills a seat no person has taken |
| Spectator | Anyone in the room who is out of the round or never had a seat in it |

| Mode | In short | Ends when | If time runs out |
|---|---|---|---|
| Classic | A caught hider is out | Every hider is out | Hiders win |
| Freeze | A caught hider freezes until a teammate thaws them | Every hider is frozen or dead | Hiders win |
| Zombie | A caught hider becomes a seeker | No hider is left | Hiders win |
| Arena | Everyone for themselves; knocked-out players come back | Time runs out | Most knockouts wins |
| Royale | Everyone for themselves, one life, a closing zone | One player is left | Most knockouts among those standing wins |
| Warfront | Red against blue, one life | One side is wiped out | The larger side wins; blue wins a tie |
| Hunger Games | Pairs of allies, one life, hunger and disasters | One player is left | Most knockouts among those standing wins |

In this document, the first three are the **hide-and-seek modes** and the other four the **water-fight modes**.

## 2. Name and Home

### Goal
Get into a room, your own or someone else's, with a name others will recognise.

### What the user sees
1. First visit: "What's your name?", a **Name** box, **Continue**, and switches for sound and music.
2. Home: the title, a one-paragraph pitch, and **Start Game**. If rooms can be joined, this reads **Start new Game**, with a **Join Room N** button for each.
3. **Playing as <name>**, which changes the name, and the sound and music switches.
4. While the list loads, "Finding rooms…". If it can't be fetched, "Cannot reach the server. Retrying…". If nothing can be started or joined, "Every room is busy. Check back in a moment."

### What happens
- A name is at most 24 characters. **Continue** stays off while the box is blank. The name is remembered on the device.
- An invite link asks for a name only if none is saved, then goes straight to the room.
- The list refreshes every 3 seconds. It shows rooms that are in the lobby or showing results and have fewer people than their player count.
- A full or playing room is not listed, but its link still works. The newcomer watches, and plays when a seat is free.
- A new room takes the lowest free number. Anyone can also name a room by typing after the `#` in the address. Letters become lower case, spaces become hyphens, and only letters, digits and hyphens are kept, up to 64 characters.
- At most 20 rooms run at once. Opening one more returns the user to Home with "The server is running its limit of 20 rooms…".

### Requirements
- R-A1: A blank name can't be submitted, and a name is never longer than 24 characters.
- R-A2: A returning visitor on the same device isn't asked for a name again.
- R-A3: An invite link leads to that room, with no stop at Home.
- R-A4: Home lists only rooms that are between games and have a free seat.
- R-A5: Home's list is never more than about 3 seconds old while the server can be reached.
- R-A6: A 21st room is refused with a message, and the user lands on Home.

## 3. Room lobby

### Goal
Gather players, agree on a game, and start it.

### What the user sees

| Part | Host | Guest |
|---|---|---|
| Heading | "Host a game in Room N" | "Playing in Room N" |
| Players | "Players (here/seats)" with **−** and **+** | The same count, no buttons |
| Names | Everyone, tagged you, host, bot, away or spectating | The same |
| Settings | All of them, with a line explaining the chosen mode and bot level, and one on how players will be split, such as "4 players · 1 seeker, picked at random" | None |
| Starting | **Start** | "Waiting for the host to start…" |
| Always | **Copy invite link**, sound, music, **Leave room** | The same |

Copying shows "Link copied! Send it to friends" for 2 seconds. Where the browser doesn't allow copying, it says "Copy the address bar to invite friends".

### What happens

| Setting | Choices | At first |
|---|---|---|
| Players | 2 to 33, people and bots together. At most 9 on Battlefield, which is where Warfront is played unless another scene is chosen, and at most 9 while the scene is left to chance | 4 |
| Mode | The seven in the overview | Classic |
| Bots | Easy, Medium, Hard, Extreme | Medium |
| Balance | From "Hiders +100%" to "Seekers +100%" in steps of 5 | Even |
| Scene | Random, or one of twelve | Random |
| Seed | A whole number, or empty for random | Empty |
| Hide (s) | 1 to 255 seconds | 15 |
| Seek (s) | 1 to 3,600 seconds | 180 |

- Scene, Seed, Hide and Seek are under **Advanced**. Choosing Sydney shows its map credit there.
- With no scene chosen, Arena is played on Arena, Royale on Island, Warfront on Battlefield and Hunger Games on Cornucopia; the button then reads "Auto: <scene>". The other three modes draw any of the twelve each round. Any mode can be played on any scene.
- Changing the mode or scene lowers the player count if it no longer fits.
- Every round lays its scene out anew, except that Sydney keeps its streets and buildings (section 11). With a seed, the first round after **Start** always gets the same layout for the same settings. The rounds that follow it by themselves differ.
- **Start** seats the people who are connected, in the order they joined, up to the player count. Bots named "Bot 1", "Bot 2" and so on fill the rest. Anyone left over watches.
- Balance changes two things. In the hide-and-seek modes it alters the seekers' running speed by up to 15% and how far they can catch by up to 25%. In every mode it alters the range of water guns by up to 25%.

| Balance | Hider's run | Seeker's run | Catching reach |
|---|---|---|---|
| Hiders +100% | 4 m a second | 3.7 m a second | 1.5 m |
| Even | 4 m a second | 4.4 m a second | 2 m |
| Seekers +100% | 4 m a second | 5.1 m a second | 2.5 m |

### Requirements
- R-B1: Only the host can change settings or start a round.
- R-B2: The player count stays between 2 and the scene's limit: 9 on Battlefield or an undecided scene, 33 on the rest.
- R-B3: Every seat without a person is filled by a bot when the round starts.
- R-B4: People beyond the player count watch instead of playing.
- R-B5: At even balance a seeker runs 10% faster than a hider.
- R-B6: A hide time outside 1–255 or a seek time outside 1–3,600 is brought back into range.
- R-B7: With no scene chosen, each water-fight mode is played on its own scene.

## 4. The round

### Goal
Hide or arm yourself before the clock runs down, then last or hunt until the round is decided.

### What the user sees

| Phase | Hiders | Seekers | Water-fight modes |
|---|---|---|---|
| Hiding | The scene, free to move | A black screen: "Hiding… N" and "Hiders are hiding. You can look soon." | Everyone sees and moves, except in Hunger Games |
| Seeking | The scene, the seekers and their catching reach | The scene | Everyone fights |
| Results | The winner, "Next round in N s", and who is in the room | The same | The same |

### What happens
- In the hide-and-seek modes the seekers are drawn at random each round. There is one, or one for every 6 players on every scene except Battlefield: 12 players have 2 seekers, 33 have 5.
- While hiding, seekers can't move. Hiders can move, eat, drink, take water guns and use them.
- In the water-fight modes nobody is blinded. Players spread out and pick up water guns, but can't squirt until the seeking starts.
- A round can end early: when its winner is settled, or when everyone on one side has left the room or the round. If the seekers leave, the hiders win, and the other way round.
- Results stay for 10 seconds, then the next round starts by itself with the same settings and a new draw of seats and roles. A host waiting in the lobby can press **Start** sooner. If they have changed the settings, the new ones start by themselves 2 seconds early.
- The host's **Back to lobby** on the results returns everyone to the lobby.

The result reads "The seeker wins", "The seekers win" (Zombie), "The hiders win", "The red side wins", "The blue side wins", "<name> wins" or "No one wins".

### Requirements
- R-C1: In the hide-and-seek modes a seeker sees nothing of the scene and can't move until the hiding time is over.
- R-C2: On a scene other than Battlefield, a round of 12 to 17 players starts with exactly 2 seekers.
- R-C3: At least one player always starts as a hider.
- R-C4: No water gun can be used before the seeking starts in a water-fight mode.
- R-C5: If the host does nothing, the next round starts 10 seconds after the last one ended.
- R-C6: If every seeker leaves, the hiders win at once.

## 5. Controls

### Goal
Move, look, jump and squirt, on a keyboard and mouse or a touch screen.

### What the user sees
One line of hints along the screen naming the controls for the device in hand, and on touch screens the stick and buttons themselves.

### What happens

| To | Keyboard and mouse | Touch |
|---|---|---|
| Move | W and S, or ↑ and ↓ | Stick at the bottom left, in any direction |
| Turn | A and D, or ← and → | Drag elsewhere on the screen |
| Look freely | Click the scene, then move the mouse; Esc frees it | Drag |
| Jump | Space | **Jump** |
| Squirt | F, left click while looking with the mouse, or **Squirt** | **Squirt** |
| Watch someone else | Tab, when out of the round | Not available |
| Circle the view | Drag, when out of the round | Drag, when out of the round |
| Music on or off | M, or the menu | The menu |
| Menu | **☰** | **☰** |

- Catching, eating, drinking and picking things up need no button. The player only has to be in the right place.
- Holding jump keeps hopping. A jump is about 1 m high.
- **Squirt** appears only while holding a water gun.
- Looking up or down moves the view and never the aim.

### Requirements
- R-D1: Every action needed to play a round can be done by touch alone.
- R-D2: The click that starts looking with the mouse doesn't also squirt.
- R-D3: **Squirt** isn't shown to a player with empty hands.

## 6. Catching: Classic, Freeze and Zombie

### Goal
Seekers catch every hider before time runs out. Hiders avoid it.

### What the user sees
1. A red wedge on the ground in front of each seeker, showing how far and how wide they can catch.
2. A message to everyone at each catch: "<name> was caught", "was frozen" or "is turning into a seeker".
3. In Freeze, a caught hider stands in ice and reads "Frozen · a teammate can thaw you".

### What happens
- A catch is automatic. The hider has to be within 2 m (at even balance), no more than 30° to either side of where the seeker faces, less than 1 m above or below, with nothing solid in between.
- A seeker's hit with a water gun counts as a catch too, from much farther away.
- A catch in the last instant counts.

| Mode | After being caught |
|---|---|
| Classic | Out for the round, and watches |
| Freeze | Can't move. Freed when one hider stays within 1.2 m for 2 seconds; stepping away starts the count again. Food, water and the danger zone can't harm a frozen hider |
| Zombie | Stands still for 3 seconds and loses any water gun, then plays on as a seeker and shares the seekers' win. On Forest and River they also take on a seeker's look and limits (section 11) |

- A hider's hit never catches. It puts any other player, seeker or fellow hider, down for 10 seconds: "You're down: Ns". Someone who is down can't move, catch, squirt, eat or thaw. A hider who is down can still be caught.

### Requirements
- R-E1: At even balance, no seeker catches by hand from more than 2 m, from behind, or through a wall.
- R-E2: In Classic a caught hider takes no further part in the round.
- R-E3: In Freeze a hider is thawed by 2 unbroken seconds of a teammate's company, and not before.
- R-E4: In Freeze the seekers win as soon as no hider is left unfrozen.
- R-E5: In Zombie a caught hider starts seeking 3 seconds after the catch.
- R-E6: A player soaked by a hider is down for 10 seconds.

## 7. Food, water and the danger zone

### Goal
Stay alive, which means coming out of hiding.

### What the user sees
1. **Food** and **Water** bars. The word beside a bar turns red below 30%.
2. "Eating the apple" with a filling bar, or "Too full for the apple".
3. Red lines on the ground and overhead at the edge of the safe area.
4. Outside it, a red glow and "Danger zone · N. Get back inside the red lines."

### What happens
- Both bars start full and drain from the first second of hiding. Full water lasts 75 seconds and full food 100 seconds.
- Standing in a spring or in open water fills an empty water bar in about 2 seconds.
- Food is eaten by standing on it until it is finished. Stepping off starts it over. There are 19 kinds, from a crumb (fills 15% in half a second) to a cookie (80% in 4 seconds). Bigger meals mostly take longer. A food is refused if less than half of it would fit.
- Eaten food comes back after a random wait, about 40 seconds on average, or 75 in Hunger Games.
- Below 30% food a player runs at three quarters of full speed, and at empty at half speed. This slows seekers too.
- The safe area shrinks over the first 60% of the seeking time, then holds. Its height comes down to just under two thirds.

| Scene and mode | Final width and length |
|---|---|
| Park, City, Kitchen, Carnival, Forest, Arena, Christmas | Half |
| River, Island, Battlefield, Cornucopia | Four fifths |
| Sydney | Nine tenths |
| Any scene in Royale or Hunger Games | A quarter |

- In most modes it closes on the middle. In Royale it closes on a random spot.

| Cause of death | Hiders in hide-and-seek modes | Seekers in hide-and-seek modes | Everyone in water-fight modes |
|---|---|---|---|
| Empty water | Yes | No | Yes |
| More than 10 seconds outside the safe area without a break | Yes | No | Yes |
| Empty food | No | No | Only in Hunger Games |

### Requirements
- R-F1: A hider who never drinks is dead 75 seconds after the round began, if not caught first.
- R-F2: A seeker in Classic, Freeze or Zombie never dies of thirst or in the danger zone.
- R-F3: Stepping back inside the red lines sets the 10 seconds back to the start.
- R-F4: Leaving a food before it is finished gives nothing.
- R-F5: Running out of food kills only in Hunger Games.
- R-F6: The safe area has stopped shrinking once 60% of the seeking time has passed.

## 8. Water guns, potions and launch pads

### Goal
Find something that gives an edge.

### What the user sees
The screen names what the player holds and what is left ("Squirter: 4 squirts"), and a cone on the ground shows where a squirt will reach. Everyone can see who is armed.

### What happens

| Water gun, weakest first | Squirts | Range at even balance |
|---|---|---|
| Water balloons | 4 | 12 m |
| Pump squirter | 6 | 16 m |
| Squirter | 6 | 24 m |
| Water blaster | 4, spreading wider | 24 m |
| Soaker | 20 seconds of squirting while held, 10 squirts a second | 32 m |

- Each scene has six places for water guns: one for each kind and a second for Water balloons.
- Walking onto one takes it if the player's hands are empty or it is stronger than what they hold. A weaker or equal one is left. Nothing can be put down or topped up.
- An emptied place is refilled after a random wait: about 60 seconds on average in the hide-and-seek modes, 45 in Hunger Games and 10 in the other three.
- A squirt flies level at chest height, takes a moment to arrive, and stops at the first player it reaches or when the middle of it meets a wall. It widens as it goes, so it can soak someone behind a wall it passes close to. Someone well above, well below or in mid-jump can be missed.

| Potion | Effect | Lasts |
|---|---|---|
| Swift | Runs 60% faster | 6 seconds |
| Veiled | Rivals can't see the player | 5 seconds |
| Leap | Jumps three and a half times as high | 8 seconds |

- There is one of each potion on a scene, drunk by walking over it. It comes back after about 45 seconds on average. A new potion replaces the one at work.
- Launch pads glow and throw whoever steps on them up to high places.

### Requirements
- R-G1: A player never swaps a stronger water gun for a weaker one.
- R-G2: A water gun that runs out leaves the player with empty hands.
- R-G3: One press gives one squirt, except with the Soaker.
- R-G4: A squirt aimed straight at a wall goes no farther than the wall.
- R-G5: No rival can see a veiled player. Allies still can.
- R-G6: Only one potion works at a time.

## 9. Water fights: Arena, Royale and Warfront

### Goal
Soak the others before they soak you.

### What the user sees
"Every rival is a target" in Arena and Royale, or "Red side" or "Blue side" in Warfront, where clothes match the side. A hit tells everyone "<name> splashed <name>: 2 more splashes and out".

### What happens
- Nobody catches by hand, and everybody runs at a hider's speed.
- The third hit knocks a player out. Hits don't wear off.

| Mode | After the third hit |
|---|---|
| Arena | Back in 3 seconds with full food and water and empty hands, at the starting place farthest from rivals |
| Royale | Out for the round |
| Warfront | Out for the round |

- In Arena, dying of thirst or in the danger zone is final for that round, but the player's knockouts still count. Even if everyone has died, the round goes on until time runs out or people leave.
- Warfront splits the players at random, half at each end of the scene. Red gets the odd player. Players can't hit their own side.
- A tie on knockouts goes to whoever came into the room first. A bot counts from the round it was first needed, so it can beat a person who joined later. If nobody was knocked out at all, Arena has no winner, while Royale goes to the earliest to arrive among those standing.

### Requirements
- R-H1: Three hits, and no fewer, knock a player out.
- R-H2: In Arena a soaked player returns after 3 seconds.
- R-H3: An Arena round runs its full time while at least two players are left in it.
- R-H4: In Royale and Warfront a player who is out doesn't return until the next round.
- R-H5: In Warfront a squirt never harms the squirter's own side.
- R-H6: If a Warfront round ends with equal numbers standing, blue wins.

## 10. Hunger Games

### Goal
Outlast everyone, at first with an ally.

### What the user sees
1. "Countdown", a ring around each pedestal, and "Stay on your pedestal until the countdown ends".
2. "District N · <name> is your ally", and later "your ally has fallen".
3. A warning such as "A wall of fire is sweeping in from the north. Run, or stand in water", shown for 6 seconds.

### What happens
- Players are paired at random and start side by side. An odd player is alone. With only two players there are no pairs.
- Stepping more than 0.9 m from the middle of the pedestal before the countdown ends is instant death. Jumping on the spot is safe.
- Three hits put a player out for good. Allies can't hit each other. When everyone left is from one district, "its pact is over" and they fight on.
- Empty food kills, as well as empty water.
- The first disaster comes 30 to 45 seconds into the seeking, and each later one 40 to 55 seconds after the one before. Fire, fog and flood take turns in a random order.

| Disaster | How it moves | Kills in | Safe places |
|---|---|---|---|
| Fire | A wall 5 m deep from a random side, slower than a well-fed player's run, dying out 70% of the way to the middle | A little over 1 second | In water, or 3 m up |
| Poison fog | Spreads from a random spot until it reaches 28 m out on Cornucopia, then hangs for 15 seconds | A little over 3 seconds | 4 m up |
| Flood | All water spreads by almost 10 m on Cornucopia over 10 seconds, stays 15, and drains in 5 | 5 seconds | Half a metre up |

- Getting clear of a disaster undoes its harm.

### Requirements
- R-I1: Leaving the pedestal before the countdown ends kills at once.
- R-I2: Allies can't harm each other while their pact holds.
- R-I3: The pact ends as soon as only one district is left.
- R-I4: No disaster comes in the first 30 seconds of the seeking.
- R-I5: Every disaster is announced to all players as it begins.

## 11. Scenes

### Goal
Know the ground: where to hide, climb and drink.

### What the user sees

| Scene | Size | What is there |
|---|---|---|
| Park | 120 × 120 m | Trees to get up into, hedges, benches, ponds that can't be entered |
| City | 120 × 120 m | Blocks on a street grid, rooftops, cars, bus stops |
| Kitchen | 120 × 120 m | A kitchen seen at the size of a beetle: counters, tables, fridges, and slots under the counters to crawl into |
| Carnival | 120 × 120 m | Big wheels with gondolas to reach, climbing walls, tents, booths |
| Forest | 120 × 120 m | Dense trees, boulders, fallen logs, rocky terraces |
| Arena | 120 × 120 m | Walled courts on three levels with walkways, towers and a central spire |
| River | 160 × 80 m | A river to wade, huts on stilts, giant trees, a temple ruin |
| Island | 160 × 160 m | Shallow sea and beach, villages, farms, woods, a lookout tower |
| Battlefield | 120 × 56 m | Two camps with watchtowers, and trenches and wrecks between |
| Cornucopia | 160 × 160 m | A golden horn with food and water guns, pedestals, woods, a lake and a stream |
| Christmas | 120 × 120 m | A living room on Christmas Eve, seen at the size of a toy: a great tree ringed by presents, a fireplace, a sofa to crawl under, bookshelves to be thrown up to, and Bible verses and pictures on the walls |
| Sydney | 160 × 160 m | The real streets around Circular Quay at an eighth of their size: a harbour to wade in and drink from, the Opera House, low roofs to be thrown up to and tall towers, with the arch of the Harbour Bridge out of reach past the edge |

### What happens
- Wading slows a player to just over half speed.
- **Sydney is the same city every round.** The streets, buildings and harbour stay where they are. The cover on the open ground in the middle, the launch pads, the springs, the starting places and the things to pick up move. Nothing to pick up lies in the harbour.
- **Forest in a hide-and-seek mode:** hiders are deer, stags, foxes and wolves, and can't hold water guns. Seekers are hunters, who can take only the Pump squirter and the Water blaster.
- **River in a hide-and-seek mode:** each seeker is a crocodile or a river warrior, decided by the order they joined the room. The crocodile is 15% slower than other seekers on land. In water it is more than twice as fast as anyone wading, and faster than a seeker runs on land. It can't be seen in water from more than 4 m away, and can't hold a water gun. The warrior can take only Water balloons and the Pump squirter.

### Requirements
- R-J1: Two rounds on one scene without a seed don't share a layout. On Sydney the streets and buildings stay the same, and the rest of the layout differs.
- R-J2: Hiders in a hide-and-seek mode on Forest never hold a water gun.
- R-J3: A crocodile in the water is hidden from hiders more than 4 m away.
- R-J4: While a round is played on Sydney, the screen shows "© OpenStreetMap contributors".

## 12. Bots

### Goal
Give a full game to any number of people, at a strength the host picks.

### What the user sees
Bots listed by name with a "bot" tag, playing by the same rules in either role.

### What happens

| Level | How they play |
|---|---|
| Easy | See 11 m, react just over half a second late, and aim wide |
| Medium | See 15 m, aim straight, search at random, and forget anyone who slips out of sight |
| Hard | Also remember for 4 seconds where someone was headed, aim ahead of a runner, and hide out of view |
| Extreme | See 18 m, remember for 8 seconds, and tell their side what they saw |

- Bots look for food, water and water guns, thaw frozen teammates, use launch pads in a chase, and run from disasters. To drink they go to a spring, or on Sydney to the harbour if that is nearer.
- A person who joins takes a bot's place at the start of the next round.

### Requirements
- R-K1: A Medium bot that loses sight of a hider doesn't follow them; a Hard bot goes to where they were headed.
- R-K2: A bot is caught, soaked and starved by the same rules as a person.

## 13. Watching, sitting out and coming back

### Goal
Stay with the group when out of the round, called away or cut off.

### What the user sees
1. Out of the round: the view circles a player who is still in, with "Watching <name> · Tab to switch".
2. Sitting out: the lobby with "A round is running. You'll play in the next one." and **Watch the round**. During the results this becomes "The round is over. The next one starts in N s, and you'll play in it." and **See the results**.
3. Cut off: "Connecting to Room N…". Others see the player tagged "away".

### What happens
- **Leave** in a guest's menu leaves the round but not the room. The guest waits in the lobby and is seated again next round if there is space.
- **Leave** in the host's menu ends the round for everyone and returns them all to the lobby.
- A host who is sitting out can change the settings. **Start** then ends the running round and begins a new one.
- A player who is cut off stands still and can be caught. Their place is kept for 10 seconds, or longer if the connection drops without warning. The page keeps trying to reconnect, at least every 5 seconds.
- Reloading the page within that time brings the player back as the same character, and still host if they were. After it, the player is gone from the round.
- When the host leaves the room, the role passes at once to whoever has been there longest. When the host is cut off, it passes after the 10 seconds. The new host reads "You are the host now".
- Opening the room in a second tab adds a second player. Duplicating the tab moves the player to the new one, and the old tab then comes back as a second player.
- A room is gone once the last person leaves, or about 10 seconds after the last one is cut off. Its link then opens a new room with the first settings, and whoever opens it is host.

### Requirements
- R-L1: A player who reloads the page comes back as the same character in the same round, if the page is back within 10 seconds.
- R-L2: A player who closes the page and stays away is removed from the round about 10 seconds later.
- R-L3: A guest's **Leave** doesn't end the round for others while enough players remain to decide it.
- R-L4: A room with people connected always has a host.
- R-L5: A guest who only came to watch never affects the round.

## 14. On-screen help and sound

### Goal
Tell the player what is happening and what is near.

### What the user sees
1. The player's role, the part of the round, the time left and "N hiders left" at the top.
2. Messages for catches, knockouts, deaths and a new host, each for 3 seconds.
3. A small map with the walls, north, the edge of the safe area, allies as pale dots and threats as red ones.
4. A corner line with the picture's speed and detail, and "GPU ready". During a round on Sydney it also credits the map: "© OpenStreetMap contributors".

### What happens
- The map reaches 30 m around the player, 35 on River and Battlefield, 45 on Island, Cornucopia and Sydney. Threats show even behind walls, and pulse within 12 m.
- In the hide-and-seek modes hiders see seekers on the map. Seekers see only each other.
- The map isn't shown to a blinded seeker or a spectator.
- There are sounds for jumping, landing, eating, drinking, squirting, hits, catches, thaws, and the start and end of a round. Other players' sounds fade with distance and can't be heard beyond 60 m.
- Music follows the round. It turns tense in the last 20 seconds, in danger, or when a threat is within 10 m. A seeker's music never gives a hider away.
- Sound and music start switched on, switch separately, and are remembered on the device. Nothing plays until the first key press, click or tap.

### Requirements
- R-M1: A seeker's map never shows a hider.
- R-M2: A hider's map shows every visible seeker in its range who is able to catch.
- R-M3: Sound can be switched off while music plays, and the other way round.
- R-M4: The sound and music choices are kept after the page is closed.

## 15. Rules that apply everywhere
- The game has no accounts. It keeps a player's name and sound choices on their device, and a place in a room belongs to the tab it was opened in.
- Rooms, results and past games are not kept.
- A player's name and moves are sent to the server and shown to the room. Pressing **Start** also sends an anonymous count of games started.
- A refused action says why: "Only the host can change the game.", "A round is already running.", "Those settings are out of range." or "You are not in a round."
- On a slow connection, what a player sees may trail slightly behind what has really happened.
- The same rules hold for people and bots.

## 16. Known limitations and gaps
- **A long countdown kills everyone in Hunger Games.** Water runs out after 75 seconds and nobody may leave their pedestal. With **Hide (s)** at 75 or more on Cornucopia, everyone dies of thirst before the fight and "No one wins". This happened in every trial. Shorter countdowns hurt too: at 70 seconds most of the players, nearly all bots, died soon after the start. The setting allows up to 255.
- **Long countdowns break Hunger Games on other scenes as well.** At 255 seconds, everyone on Park died at 75 seconds. On River a player who started in water once won in the middle of the countdown.
- **Hiders see seekers through walls.** Their map marks the seekers in range from the start, except one who is down, veiled or a crocodile in the water, while seekers get no help at all.
- **Hiders can knock each other out.** A hider's squirt puts a fellow hider down for 10 seconds, in the seeker's reach.
- **Seekers can be soaked while blind.** Hiders may squirt during the hiding time, so a seeker can begin the hunt already down.
- **A seeker can be kept down.** Nothing protects a seeker who has just got up. In a trial, one hider with a Squirter kept a seeker down for almost a full minute.
- **The first person in a room is never the crocodile.** On River that is normally the host, who can only ever hunt there as a river warrior.
- **"N hiders left" misleads.** In Arena, Royale and Hunger Games it counts every player, and in Warfront only the blue side. It also drops when a rival drinks Veiled, which gives them away.
- **There is no score.** Arena is won on knockouts, but no count is shown during the round or in the results. Hits taken appear only in a passing message. Ties go silently to whoever came into the room first.
- **Water guns can hit around cover.** The edge of a squirt isn't stopped by walls. In trials the Squirter, Water blaster and Soaker all caught a hider standing out of sight behind a solid wall.
- **Arena can go on with nobody in it.** When every player has died of thirst or in the danger zone, the clock keeps running on an empty scene.
- **Arena brings back only the soaked.** Someone who dies of thirst or in the danger zone is out until the next round, though the same player would be back in 3 seconds after three hits.
- **The host's Leave ends everyone's round.** It has the same label as a guest's, asks for no confirmation, and is explained only by text that appears under a resting mouse, so never on a touch screen.
- **Guests can't see what they are about to play.** The lobby shows them no mode, scene or times.
- **Every room is public.** Home offers any open room to anyone. There are no private rooms, no way to remove a player, and no chat.
- **Random scene means 9 players at most.** Eleven of the twelve scenes take 33, but leaving the choice open applies the smallest limit.
- **Some wording doesn't match the rules.** Freeze says a "touch" thaws, but it takes 2 seconds. Veiled says "The seeker can't see you" in modes with no seeker. Classic and Freeze say "The seeker wins" when there were five. Water-fight modes say "Hiding" when nobody hides, and don't say that squirting is off. Balance is offered in modes with no seekers, where it only changes the range of water guns.
- **Animals and crocodiles aren't told their limits.** Walking onto a water gun they can't hold does nothing, without a message. A crocodile's label says only "Seeker", and nothing says that water hides it.
- **Touch spectators can't change whom they watch.** The screen still tells them to press Tab.
- **No sidestep on a keyboard, and no aiming up or down.** The touch stick can sidestep. A player on a roof can't be squirted from the street.
- **Disasters are silent.** The warning in Hunger Games is text only.
- **Without working graphics the round goes on unseen.** Only the small corner line says so.
- **A name can't be changed inside a room**, and the only way to skip every coming round is to leave the room.

### Not confirmed
- Most of this hasn't been checked by playing in a browser. The Hunger Games, water gun and Arena problems above were confirmed by running the game's rules on their own.
- Christmas and Sydney were read but not played, so how they look and how smoothly they run hasn't been seen.
- How long the game takes to notice a connection that drops without warning. It may differ between the public site and a game hosted at home.
- Whether the public site runs exactly this version.
- Who receives the anonymous count of games started.
- How well the game runs on older phones, and whether any browser is turned away.

<!-- lightprd: branch main, commit a15870f, 2027-01-01 -->
