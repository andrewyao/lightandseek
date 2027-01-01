# PRD: Light & Seek, water guns and the River crocodile

**Status:** Describes the product as it ships
**Scope:** Finding, holding and using water toys in every mode, and the crocodile that hunts in the River scene. Leaves out the lobby, food and water, potions, the danger zone, the arena's fire, fog and flood, how each mode is won, and how bots play beyond their use of toys.
**Last updated:** 2027-01-01

## 1. Overview

Light & Seek is a multiplayer game of hide and seek. Water toys lie around every scene for players to pick up, though some seekers can hold only certain ones, and animals none. What a soaking does depends on the mode and on who did the squirting. In the River scene some seekers are crocodiles: they can't hold a toy, but they swim fast and can't be seen in the water until they are close.

```
Walk onto a toy ──→ Aim and squirt ──→ Hit ──→ hider's squirt:   target is down for 10 s
                         ▲              │      seeker's squirt:  hider is caught
                         └── squirts ───┘      fighting modes:   third hit knocks out
                              left
```

| Modes | Who is against whom | Crocodiles on the River |
|---|---|---|
| **Hide-and-seek modes:** Classic, Freeze, Zombie | Seekers against hiders | Yes |
| **Fighting modes:** Arena, Royale, Warfront, Hunger Games | Everyone for themselves, two sides, or pairs. Nobody catches by hand | No, everyone is a person |

Distances are in metres. A player stands about 1 metre tall. Speeds and distances are for a **Balance** of "Even" unless stated.

## 2. The toys

The game's hints call any of these a "water gun". Weakest first:

| Toy | Uses | Reach | Time to fly that far | Width of the splash at full reach |
|---|---|---|---|---|
| Water balloons | 4 | 12 m | 0.6 s | 1.2 m |
| Pump squirter | 6 | 16 m | 0.5 s | 2.7 m |
| Squirter | 6 | 24 m | 0.4 s | 5.2 m |
| Water blaster | 4 | 24 m | 0.4 s | 7.7 m |
| Soaker | 20 seconds of spray | 32 m | 0.5 s | 5.3 m |

- Every toy starts narrow, 0.6 to 1 m wide, and widens as it flies. Up close, aim matters more.
- The host's **Balance** slider changes every toy's reach, for hiders and seekers alike: a quarter longer at "Seekers +100%", a quarter shorter at "Hiders +100%".

Who can hold what:

| Player | Can hold |
|---|---|
| Anyone in a fighting mode, and anyone in hide-and-seek outside the Forest and the River | Every toy |
| River hiders | Every toy |
| River seekers on foot (a person with a woven shoulder bag) | Water balloons, Pump squirter |
| River crocodiles | Nothing |
| Forest hiders (animals) | Nothing |
| Forest seekers (orange cap and pack) | Pump squirter, Water blaster |

## 3. Getting a toy

### Goal
Find a toy, and trade up to a better one.

### What the user sees
1. Toys lie on round stone slabs with a glowing rim. An empty slab disappears until it is restocked.
2. Walking onto one puts it in the player's hand. Everyone who can see the player can see the toy.
3. A label shows what is held and what is left, such as "Pump squirter: 6 squirts" or "Soaker: 20 s". On a computer it adds "(F to squirt)".
4. A round **Squirt** button appears in the bottom-right corner, on computers and phones.
5. A yellow stripe on the ground shows where the toy will reach.

### What happens
- Each scene has six toy spots: one for each toy and a second for Water balloons. The spots are picked afresh each round; in the Cornucopia scene they are always in or just outside the mouth of the golden horn. Each holds the same toy all round.
- Toys can be taken from the start of the hiding countdown. A seeker waiting out the countdown can't go and get one.
- A player takes a toy they can hold if their hands are empty or it is better than the one they have. The old toy is gone; it isn't dropped.
- An equal or weaker toy is left alone, even if the one in hand is almost empty.
- A toy disappears from the hand with its last squirt.
- An emptied spot restocks after a random wait. The average is 1 minute in hide-and-seek, 10 seconds in Arena, Royale and Warfront, and 45 seconds in Hunger Games.
- A player who is frozen or down keeps the toy, though the label is hidden while they are frozen. One who turns into a seeker in Zombie, or is knocked out in Arena, loses it.

### Requirements
- R-A1: Walking onto a toy with empty hands picks it up full, if that player can hold it.
- R-A2: Walking onto a better toy that the player can hold swaps to it. Walking onto an equal or weaker one changes nothing.
- R-A3: An emptied spot gives nothing until it restocks.
- R-A4: While a player holding a toy is on their feet or down, the label matches the squirts or seconds left. It goes away with the last one.
- R-A5: River crocodiles and Forest animals never pick up a toy.

## 4. Squirting

### Goal
Hit someone before they get close or get away.

### What the user sees
| Device | Aim | Squirt |
|---|---|---|
| Keyboard | Turn with A/D or ←/→ | **F**, or the **Squirt** button |
| Mouse | Click the scene once to look with the mouse | Left click after that |
| Touch | Drag to look | **Squirt** button |

A stream of water, or a balloon, flies out and bursts where it lands. A squirt and a hit each have their own sound. Both are quieter with distance and can't be heard beyond 60 m. A seeker waiting out the countdown hears squirts faintly, without learning where they came from.

### What happens
- One press is one squirt, however long it is held. The Soaker sprays for as long as the button is held, 10 squirts a second.
- There is no reloading or waiting between presses.
- Squirts take time to arrive, so a moving target can step aside.
- They fly level from chest height, the way the player faces. Looking up or down makes no difference.
- A squirt stops at the first person it can hit, at something solid, or at the end of its reach. It can still catch someone standing close behind a wall: see **Known limitations**.
- It passes over anyone whose feet are more than 0.4 m below the squirter's, and under anyone more than 0.6 m above.
- In hide-and-seek, hiders can squirt during the countdown. In the fighting modes nobody can until it ends.

### Requirements
- R-B1: With any toy but the Soaker, holding the button down uses one squirt.
- R-B2: A full Soaker held down lasts 20 seconds.
- R-B3: Moving the view up or down doesn't change where a squirt goes.
- R-B4: In the fighting modes, pressing **Squirt** during the countdown uses nothing up.

## 5. What a hit does

### Goal
Slow a seeker down, catch from a distance, or knock a rival out.

### What the user sees
- **Hide-and-seek, hit by a hider:** everyone reads "Ann soaked Ben: down for 10s". Ben falls over and sees a countdown, "You're down: 10s".
- **Hide-and-seek, hider hit by a seeker:** the same message as a catch by hand, such as "Ann was caught".
- **Fighting modes:** "Ann splashed Ben: 2 more splashes and out". At the third hit it is "Ann soaked Ben" in Arena and "Ben is out" in the others.

### What happens

| Mode | Hit by a hider | Hider hit by a seeker |
|---|---|---|
| Classic | Down for 10 seconds | Out |
| Freeze | Down for 10 seconds | Frozen until a teammate thaws them |
| Zombie | Down for 10 seconds | Turns into a seeker after 3 seconds |

- A hider's squirt hits **other hiders** as well as seekers. A seeker's squirt passes through other seekers.
- Someone who is down can't move, squirt, catch, eat, thaw a friend or pick anything up. They still get hungry and thirsty, and a hider who is down can still be caught.
- Hiders' squirts pass through anyone already down, frozen or turning, so a second hit doesn't add time. The moment someone is up, they can be put down again.
- In the fighting modes three hits knock a player out, whoever they came from. Hits don't wear off with time. Allies can't be hit: your side in Warfront, or your partner in Hunger Games while the pairing lasts.
- In Arena a knocked-out player is down for 3 seconds, then returns far from rivals, with no hits and no toy. In the other fighting modes they are out for the round.

### Requirements
- R-C1: In hide-and-seek, anyone hit by a hider is down for 10 seconds, unless they are already down, frozen or turning. That includes a seeker waiting out the countdown.
- R-C2: A seeker who is down can't catch anyone, even someone right beside them.
- R-C3: A hider hit by a seeker is caught just as if by hand, including one who is already down.
- R-C4: In the fighting modes the first two hits don't stop a player, and the third knocks them out.
- R-C5: In Arena a knocked-out player is back after 3 seconds with empty hands.

## 6. The River crocodile

### Goal
For the crocodile: wait unseen in the river and strike. For hiders: cross or drink without being taken.

### What the user sees
| Who | What they see |
|---|---|
| The crocodile's player | Their own crocodile from behind, with only its back and eyes above the water, and a red wedge showing its reach |
| A hider more than 4 m away | Nothing: no crocodile, no wedge, and no dot on the small map |
| A hider within 4 m | The crocodile, its wedge, and a pulsing red dot on the small map |
| Other seekers | The crocodile, always |

Out of the water a crocodile is as visible as any seeker, and shows on hiders' small maps within 35 m. One that is down rolls belly-up.

### What happens
**Who is one.** River hide-and-seek has one seeker for every full six players, and always at least one. They are picked at random, and each is either a crocodile or a person on foot.
- Which one depends on the order players came into the room. The first to arrive is always on foot, the second always a crocodile, and so on in turn. Bots take places in that order too, when a round first needs them.
- A player keeps the same kind for as long as they stay in the room.
- In Zombie, a caught hider becomes a crocodile or a seeker on foot by the same rule.

**How it moves**, in metres a second, when well fed:

| | On land | In the river |
|---|---|---|
| Crocodile | 3.7 | 5.6 |
| Seeker on foot | 4.4 | 2.4 |
| Hider | 4.0 | 2.2 |

**Hiding in the water.**
- It is hidden from hiders more than 4 m away, measured along the ground, whenever it is in the river. Moving doesn't give it away.
- A jump shows it for about half a second. Standing on the wrecked boat shows it too. The small drinking pools don't hide it.
- It can be squirted while unseen. It goes down for the usual 10 seconds and stays hidden from hiders more than 4 m away.

**Catching.** It catches like any seeker, by getting a hider inside the red wedge: within 2 m, in front of it, less than 1 m above or below, with nothing solid between. Balance moves that distance between 1.5 and 2.5 m.

### Requirements
- R-D1: In River hide-and-seek, a crocodile in the river, not jumping or on the wreck, and more than 4 m from a hider who is still in the round doesn't appear on that hider's screen or small map.
- R-D2: A crocodile within 4 m of a hider, or out of the water, is visible unless something solid is in the way or it has drunk a potion that hides it.
- R-D3: A crocodile is faster in the river than on land, and everyone else is slower.
- R-D4: A hider's squirt that reaches a crocodile puts it down, seen or unseen.
- R-D5: No one is a crocodile in Arena, Royale, Warfront or Hunger Games, or in any scene but the River.

## 7. Rules that apply everywhere
- Bots follow the same rules for toys, hits and hidden crocodiles. A bot hider doesn't know a crocodile is there until it is within 4 m.
- In hide-and-seek, bots use a toy they happen to walk over but don't go looking for one. In the fighting modes they do.
- Bot hiders don't aim at teammates.
- Squirts still in the air when a round ends do nothing.

## 8. Known limitations and gaps

**Toys**
- **One hider can hold a seeker down almost without a break.** Nothing protects a seeker who has just got up. In a test at 5 m, six uses of a Squirter kept a seeker down for 60 seconds, with under half a second on their feet in all. A Soaker did it for over a minute and used less than 2 of its 20 seconds of spray.
- **Squirts go through walls.** The wide edge of a splash isn't stopped by anything solid, so hiding close behind a wall, a tree or a corner isn't safe. The farther the squirt has flown, the deeper it reaches:

  | Toy | With a wall 10 m away, hits someone this far past its near side |
  |---|---|
  | Water balloons | 0.5 m |
  | Pump squirter | 1 m |
  | Squirter | 1.5 m |
  | Water blaster | 2.1 m |
  | Soaker | 1.2 m |

- **Hiders can spoil the start of the hunt.** Squirting the seeker just before the countdown ends leaves them down as the hunt begins. In a test this cost 9 seconds.
- **One step of height makes a squirt useless.** From a fallen log, the wreck or a hut's step, squirts miss anyone standing on the ground, at any distance. The yellow stripe doesn't show this, and a seeker on the ground can still catch the player up there.
- **A nearly empty toy can't be topped up or put down.** It has to be used up first.
- **Being refused a toy isn't explained.** A seeker on the River or in the Forest can stand on a toy they can't hold and nothing happens.
- **Squirt shows when it can't work**: during the countdown in the fighting modes, and while the player is down.
- **Nothing on screen keeps count of hits.** In the fighting modes the message fades after 3 seconds, and there is no other sign of how many a player has taken.
- **The hint on phones doesn't mention toys.** The one on computers does.

**Crocodile**
- **The first person in a room can never be the crocodile.** That is normally the host, so someone playing alone with bots can meet crocodiles but never be one. In 1,200 River rounds the first player was a seeker 314 times and a crocodile in none.
- **The game doesn't say you are one, or how it works.** The top of the screen just says "Seeker". Nothing mentions swimming, staying hidden or not being able to hold toys.
- **There is almost no time to react.** A crocodile swimming straight at a hider who stood still caught them 0.35 seconds after it came into view.
- **On land it can't run a hider down.** It is slower than a well-fed hider until Balance is at "Seekers +50%" or more.
- **Hopping beats wading.** Holding jump takes a hider through the river at 3.7 metres a second instead of 2.2. It slows a crocodile to 4.0 and keeps showing it.
- **Toys can lie in the river**, where crocodiles wait: about 1 in 6 of the 1,800 toys on 300 River maps.
- **Caught players still can't see it.** While they watch the round, a swimming crocodile is hidden unless it is within 4 m of where they were caught, even when they are watching someone right beside it. People who joined to watch see it all the time.

### Not confirmed
- Squirting with a left click. The test browser wouldn't hand over the mouse, so only **F** and the **Squirt** button were seen to work.
- How seekers on foot look. The shoulder bag, orange cap and pack were not seen on screen.
- Play on a real phone. The touch layout and **Squirt** button were tried in a phone-sized window on a computer.
- How the sounds come across. The game was seen to play them at the right moments, but nobody listened.
- How squirts and hidden crocodiles behave on a slow connection.

<!-- lightprd: branch main, commit a15870f, 2027-01-01 -->
