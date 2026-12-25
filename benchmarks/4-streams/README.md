# Performance with 4 streams

English · [繁體中文](README.zh-TW.md)

CasterWall, MultiTwitch and ViewGrid with the same four Twitch streams, measured on one Mac on 25 and 26 December 2026. **The developer of CasterWall made this test.** The data and the script that draws the charts are in this folder, so you can check every figure.

## In short

- **CPU:** CasterWall used 27.2% of one core without chat and 35.4% with chat. MultiTwitch in Chrome used 59.3% and 64.2%.
- **Memory:** CasterWall used 257 MB without chat and 487 MB with chat. MultiTwitch in Chrome used 1,091 MB and 1,727 MB.
- **Picture:** CasterWall decoded about 27% fewer pixels per second. It played one stream at 1080p60 and three at 480p30. MultiTwitch played four at 720p60.
- **Not shown:** that CasterWall decodes video more cheaply. In the main session, CPU per decoded pixel was about equal in the same web engine without chat.
- **ViewGrid:** in a separate session, ViewGrid and MultiTwitch in Chrome were close to each other. Without chat they used 58.7% and 57.7% of one core, and CasterWall 22.4% with the smaller picture.

All these figures are medians of three accepted runs each. The two sessions had different channels, so do not compare their figures with each other.

## CasterWall and MultiTwitch in Chrome

CasterWall ran with its built-in player and automatic quality.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="charts/main.en.dark.svg">
  <img src="charts/main.en.light.svg" width="480" alt="Bar chart, medians of three runs with 4 streams. CPU in % of one core without chat: CasterWall 27.2, MultiTwitch in Chrome 59.3. With chat: 35.4 and 64.2. Memory in MB without chat: 257 and 1,091. With chat: 487 and 1,727.">
</picture>

| Without chat | CasterWall, built-in | MultiTwitch, Chrome |
| --- | --- | --- |
| Runs | 3 | 3 |
| CPU, % of one core | 27.2 (25.6 to 27.4) | 59.3 (56.2 to 60.1) |
| CPU, 95th percentile | 29.5 (28.4 to 32.5) | 63.4 (62.0 to 64.2) |
| Memory, MB | 257 (256 to 263) | 1,091 (1,089 to 1,096) |
| Million pixels per second | 161.4 (161.1 to 161.4) | 221.1 (218.3 to 221.6) |
| CPU ms per million pixels | 1.69 (1.59 to 1.70) | 2.68 (2.57 to 2.72) |
| Received, Mbit/s | 12.4 (12.3 to 12.9) | 14.1 (14.0 to 14.3) |
| Buffered in stream 1, s | 1.7 (1.7 to 2.0) | 1.9 (1.1 to 2.1) |
| Buffered in the others, s | 5.8 (5.6 to 6.1) | 1.8 (1.6 to 2.1) |

| With chat | CasterWall, built-in | MultiTwitch, Chrome |
| --- | --- | --- |
| Runs | 3 | 3 |
| CPU, % of one core | 35.4 (33.1 to 40.9) | 64.2 (62.7 to 70.6) |
| CPU, 95th percentile | 46.8 (46.6 to 63.5) | 102.6 (102.1 to 103.4) |
| Memory, MB | 487 (456 to 505) | 1,727 (1,585 to 1,857) |
| Million pixels per second | 161.3 (161.1 to 161.4) | 222.3 (221.1 to 222.8) |
| CPU ms per million pixels | 2.20 (2.06 to 2.53) | 2.90 (2.81 to 3.18) |
| Received, Mbit/s | 12.6 (12.5 to 12.9) | 14.2 (14.1 to 14.4) |
| Buffered in stream 1, s | 1.8 (1.7 to 1.9) | 1.5 (1.1 to 2.4) |
| Buffered in the others, s | 5.5 (5.3 to 5.9) | 2.3 (1.6 to 3.1) |

Each cell gives the median, with the lowest and highest run in brackets. 1 MB is 1,048,576 bytes here. One MultiTwitch stream played at about 57 instead of 60 frames per second in one run without chat.

**What is worse in CasterWall**

- Three of its four streams had a lower resolution and half the frame rate.
- Those three streams had about 5.8 s of video buffered without chat, against about 1.8 s in MultiTwitch in Chrome. Delay behind live was not measured.
- With chat, CasterWall connects only the chat in front. After you change tabs, it has to connect to the next chat first. MultiTwitch keeps four chat pages loaded, which takes more memory but has every chat ready.

## Same web engine

CasterWall uses WebKit, the web engine of macOS. As a control, MultiTwitch and ViewGrid also ran in a plain WebKit window (WKWebView), and CasterWall also ran with the official Twitch player. This separates the app from the browser and the picture quality.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="charts/same-engine.en.dark.svg">
  <img src="charts/same-engine.en.light.svg" width="480" alt="Bar chart, without chat in WebKit. Million decoded pixels per second: CasterWall built-in 161.4, CasterWall official 221.1, MultiTwitch 221.3, ViewGrid 221.4. CPU milliseconds per million pixels: 1.69, 1.66, 1.66 and 1.71.">
</picture>

| Without chat | CasterWall, built-in | CasterWall, official | MultiTwitch, WebKit | ViewGrid, WebKit |
| --- | --- | --- | --- | --- |
| Runs | 3 | 2 | 1 | 1 |
| CPU, % of one core | 27.2 (25.6 to 27.4) | 36.8 (36.2 to 37.3) | 36.8 | 37.8 |
| CPU, 95th percentile | 29.5 (28.4 to 32.5) | 48.7 (47.1 to 50.3) | 49.2 | 51.2 |
| Memory, MB | 257 (256 to 263) | 954 (947 to 960) | 964 | 1,060 |
| Million pixels per second | 161.4 (161.1 to 161.4) | 221.1 (220.8 to 221.3) | 221.3 | 221.4 |
| CPU ms per million pixels | 1.69 (1.59 to 1.70) | 1.66 (1.64 to 1.69) | 1.66 | 1.71 |
| Received, Mbit/s | 12.4 (12.3 to 12.9) | 13.7 (13.7 to 13.8) | 13.7 | 13.8 |
| Buffered in stream 1, s | 1.7 (1.7 to 2.0) | 8.2 (7.9 to 8.4) | 5.8 | 5.8 |
| Buffered in the others, s | 5.8 (5.6 to 6.1) | 5.7 (5.5 to 5.9) | 4.9 | 4.6 |

CPU time per million decoded pixels was about equal: 1.69 ms with CasterWall's built-in player (3 runs), 1.66 ms with its official player (2 runs), 1.66 ms in MultiTwitch (1 run) and 1.71 ms in ViewGrid (1 run). So the lower CPU of the built-in player goes along with the smaller picture here. MultiTwitch used 36.8% of one core in WebKit (1 run) and 59.3% in Chrome, so the browser seems to matter as well.

| With chat | CasterWall, built-in | MultiTwitch, WebKit | ViewGrid, WebKit |
| --- | --- | --- | --- |
| Runs | 3 | 2 | 2 |
| CPU, % of one core | 35.4 (33.1 to 40.9) | 60.3 (58.4 to 62.2) | 48.1 (47.4 to 48.8) |
| CPU, 95th percentile | 46.8 (46.6 to 63.5) | 93.6 (85.0 to 102.1) | 67.3 (64.2 to 70.3) |
| Memory, MB | 487 (456 to 505) | 1,741 (1,671 to 1,810) | 1,446 (1,398 to 1,494) |
| Million pixels per second | 161.3 (161.1 to 161.4) | 221.0 (220.9 to 221.0) | 219.1 (217.3 to 220.8) |
| CPU ms per million pixels | 2.20 (2.06 to 2.53) | 2.73 (2.64 to 2.82) | 2.20 (2.18 to 2.21) |
| Received, Mbit/s | 12.6 (12.5 to 12.9) | 13.7 (13.6 to 13.9) | 13.7 (13.6 to 13.8) |
| Buffered in stream 1, s | 1.8 (1.7 to 1.9) | 7.4 (6.9 to 7.8) | 5.6 (4.2 to 6.9) |
| Buffered in the others, s | 5.5 (5.3 to 5.9) | 7.8 (7.4 to 8.1) | 6.0 (5.0 to 6.9) |

CasterWall with the official player was not measured with chat. In this session ViewGrid's notice, described below, was on screen in its WebKit runs. No stream paused because of it there.

## ViewGrid

**These runs come from a separate session on 25 and 26 December 2026**, with other channels. Compare them only with each other, not with the tables above.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="charts/viewgrid.en.dark.svg">
  <img src="charts/viewgrid.en.light.svg" width="480" alt="Bar chart, medians of three runs, except ViewGrid in Chrome with chat with two runs and ViewGrid in WebKit with one run each. CPU in % of one core without chat: CasterWall 22.4, MultiTwitch in Chrome 57.7, ViewGrid in Chrome 58.7, ViewGrid in WebKit 38.5. With chat: 26.6, 64.0, 59.6 and 39.9. Memory in MB without chat: 255, 1,112, 1,253 and 1,041. With chat: 360, 1,536, 1,420 and 1,297.">
</picture>

| Without chat | CasterWall, built-in | MultiTwitch, Chrome | ViewGrid, Chrome | ViewGrid, WebKit |
| --- | --- | --- | --- | --- |
| Runs | 3 | 3 | 3 | 1 |
| CPU, % of one core | 22.4 (22.1 to 22.7) | 57.7 (56.8 to 58.1) | 58.7 (58.1 to 59.1) | 38.5 |
| CPU, 95th percentile | 27.2 (25.0 to 27.9) | 62.3 (61.4 to 63.1) | 65.4 (63.3 to 66.5) | 54.2 |
| Memory, MB | 255 (254 to 257) | 1,112 (1,059 to 1,115) | 1,253 (1,237 to 1,268) | 1,041 |
| Million pixels per second | 161.6 (161.0 to 161.6) | 222.2 (222.0 to 222.8) | 222.1 (221.1 to 222.2) | 221.0 |
| CPU ms per million pixels | 1.39 (1.37 to 1.41) | 2.60 (2.56 to 2.61) | 2.64 (2.62 to 2.67) | 1.74 |
| Received, Mbit/s | 10.9 (10.8 to 11.1) | 13.9 (13.1 to 14.0) | 14.0 (13.9 to 14.2) | 13.8 |
| Buffered in stream 1, s | 5.5 (5.5 to 6.0) | 3.3 (1.7 to 3.8) | 2.9 (2.0 to 4.7) | 4.7 |
| Buffered in the others, s | 5.7 (5.5 to 6.0) | 2.5 (2.2 to 3.7) | 2.7 (1.8 to 2.7) | 5.0 |

| With chat | CasterWall, built-in | MultiTwitch, Chrome | ViewGrid, Chrome | ViewGrid, WebKit |
| --- | --- | --- | --- | --- |
| Runs | 3 | 3 | 2 | 1 |
| CPU, % of one core | 26.6 (22.4 to 35.4) | 64.0 (61.6 to 66.9) | 59.6 (59.4 to 59.7) | 39.9 |
| CPU, 95th percentile | 38.5 (28.5 to 56.4) | 98.3 (91.4 to 101.8) | 63.5 (63.1 to 63.8) | 59.3 |
| Memory, MB | 360 (308 to 465) | 1,536 (1,486 to 1,653) | 1,420 (1,395 to 1,444) | 1,297 |
| Million pixels per second | 161.1 (161.1 to 161.3) | 222.8 (221.2 to 222.8) | 222.3 (221.5 to 223.1) | 221.4 |
| CPU ms per million pixels | 1.65 (1.39 to 2.20) | 2.87 (2.79 to 3.00) | 2.68 (2.66 to 2.70) | 1.80 |
| Received, Mbit/s | 10.9 (10.7 to 10.9) | 14.2 (14.0 to 14.4) | 14.0 (13.9 to 14.0) | 13.8 |
| Buffered in stream 1, s | 5.5 (5.5 to 5.5) | 3.3 (1.5 to 3.5) | 3.7 (2.5 to 4.8) | 3.2 |
| Buffered in the others, s | 5.7 (5.6 to 7.0) | 2.4 (1.3 to 2.9) | 3.7 (2.5 to 4.8) | 7.0 |

ViewGrid and MultiTwitch in Chrome were close to each other in CPU, with and without chat. CasterWall used less CPU and memory than both, but it also decoded less picture.

- **Picture:** CasterWall decoded about 27% fewer pixels per second than MultiTwitch without chat and 28% fewer with chat. It played one stream at 1080p60 and three at 480p30. The other two played four at 720p60, except for one MultiTwitch stream that was at 1080p in 2 of 60 readings of one run with chat.
- **CasterWall with chat varied widely:** from 22.4% to 35.4% of one core. We did not examine the reason.
- **ViewGrid in Chrome with chat has 2 runs.** In round 1, Twitch ads filled 10.7%, 17.2% and 18.4% of stream time in its three attempts. The limit is 5%.
- **ViewGrid in WebKit has 1 run without and 1 with chat,** both from round 1. In rounds 2 and 3, streams stopped playing in all 8 attempts. The cause is not known, and we do not count it as a fault of ViewGrid.
- **Conditions were uneven.** Chat messages in all four streams together ranged from 105 to 369 per minute between the accepted runs of round 1, and from 105 to 888 over all rounds.
- **CPU per pixel, without chat:** 1.39 ms in CasterWall, 2.60 ms in MultiTwitch in Chrome, 2.64 ms in ViewGrid in Chrome and 1.74 ms in ViewGrid in WebKit. The last figure is a single run, too little to explain the difference from CasterWall in the same engine.
- **Buffer:** CasterWall had about 5.5 s of video buffered in the selected stream without chat, against 3.3 s in MultiTwitch and 2.9 s in ViewGrid, both in Chrome.
- **Sign-in:** ViewGrid was signed in with a free account, because guests can watch for 15 minutes a day only. CasterWall and MultiTwitch were not signed in.
- **Page ads:** ViewGrid's own ads were visible all the time and left less room for the streams. In Chrome they were between 474 x 266 and 503 x 283, against 771 x 434 in MultiTwitch.
- **Notice:** two minutes after a grid opens, ViewGrid asks signed-in users to follow its channels. In Chrome, Twitch's player then pauses the bottom row until the notice is dismissed, and in our checks the streams did not start again by themselves. We dismissed the notice in a separate load before this session, and it appeared in none of its runs. In the main session we had not, so all 10 ViewGrid runs in Chrome in its three final rounds were rejected.

## What the figures do not show

- **Other computers.** This is one very fast Mac with one display. Slower Macs and Windows will differ.
- **Small differences.** No setup has more than three accepted runs, and some have only one or two.
- **Other numbers of streams.** Only 4 streams were measured.
- **Everyday use with ads.** Only runs with few ads and no stopped stream count, so accepted runs favour quiet moments.
- **Ads in the built-in player.** None was detected. That does not prove that none was shown, because the detection has never seen a real ad there.
- **MultiTwitch with chat merely hidden.** For the runs without chat, its chat pages were blocked. A visitor who only hides chat still has them loaded, so this favours MultiTwitch.
- **CasterWall signed in.** It then keeps the chats of all docked tabs connected and does more work.
- **Graphics hardware, power and delay behind live.** These were not measured reliably or not at all.

## Method

- **Rounds:** all setups in a round play the same channels, one setup after another. The order changes between rounds.
- **Runs:** at least 60 s of warm-up, then 120 s of measuring. Measuring starts once every stream plays without an ad, or after 180 more seconds.
- **CPU:** all processes of the app and its web engine, read every second. 100% is one full core. The system process that draws windows is not included.
- **Memory:** the physical footprint of the same processes, averaged over the measuring time.
- **Picture:** decoded size and frames, read from every video.
- **Channels:** the most watched live channels at the start of the round, without mature or labelled ones and those with too few quality levels. The channels are not listed here.
- **Window:** 1920 x 979 points for every product, streams muted.

A run is rejected if a stream stops, ads fill more than 5% of stream time, other software uses more than 100% of one core on average, or the window or chat is not as planned. It is then repeated up to twice. A setup whose streams stopped in all three attempts of a round gets only one attempt in later rounds.

### Mac and versions

| | |
| --- | --- |
| Mac | Apple M5 Max, 18 CPU cores, 128 GB memory |
| Display | 2560 x 1440, 144 Hz |
| macOS | 27.2.1 (26B131) |
| WebKit | 22625.2.8.11.9 |
| Google Chrome | 159.0.8154.113 |
| CasterWall | 0.7.5, built from source with a test change that keeps it off the developer's data and credentials |
| MultiTwitch and ViewGrid | Their websites on those days |

### Conditions

Game categories at the start of each round, and ranges over its accepted runs. Main session:

| Round | Game categories (streams) | Viewers in total | Chat messages per minute in total |
| --- | --- | --- | --- |
| 1 | Just Chatting (4) | 117,007 to 132,636 | 786 to 1,577 |
| 2 | Just Chatting (3), Other categories (1) | 114,039 to 116,925 | 544 to 824 |
| 3 | Just Chatting (3), Other categories (1) | 113,765 to 118,818 | 406 to 610 |

ViewGrid session:

| Round | Game categories (streams) | Viewers in total | Chat messages per minute in total |
| --- | --- | --- | --- |
| 1 | Just Chatting (1), Other categories (3) | 53,491 to 55,823 | 105 to 369 |
| 2 | Just Chatting (3), Other categories (1) | 46,563 to 51,612 | 306 to 604 |
| 3 | Just Chatting (1), Other categories (3) | 61,371 to 62,746 | 639 to 888 |

Other software on the same Mac used 58% to 83% of one core during the accepted runs of the main session. In the ViewGrid session it was 58% to 94%. Viewers and chat were not equal between the runs of a round, as the ranges show.

## Accepted, rejected and superseded runs

The main session has 107 runs: 20 accepted, 33 rejected and 54 superseded.

| Setup | Accepted | Rejected | Superseded |
| --- | --- | --- | --- |
| CasterWall, built-in, without chat | 3 | 0 | 4 |
| CasterWall, built-in, with chat | 3 | 0 | 4 |
| MultiTwitch, Chrome, without chat | 3 | 1 | 7 |
| MultiTwitch, Chrome, with chat | 3 | 2 | 6 |
| CasterWall, official, without chat | 2 | 4 | 0 |
| MultiTwitch, WebKit, without chat | 1 | 4 | 7 |
| MultiTwitch, WebKit, with chat | 2 | 3 | 10 |
| ViewGrid, WebKit, without chat | 1 | 4 | 4 |
| ViewGrid, WebKit, with chat | 2 | 5 | 4 |
| ViewGrid, Chrome, without chat | 0 | 5 | 4 |
| ViewGrid, Chrome, with chat | 0 | 5 | 4 |

- **Rejected:** 28 runs had a stopped stream, and 13 of these also had too many ads. 4 had only too many ads and 1 only too much load from other software.
- **Stopped streams in WebKit:** Twitch's official player sometimes stopped there, also inside CasterWall. The cause is not known, and we do not count it as a fault of MultiTwitch or ViewGrid.
- **Superseded:** their round started again with other channels, so they do not count even if nothing was wrong with them.

The ViewGrid session has 69 runs: 19 accepted, 15 rejected and 35 superseded.

| Setup | Accepted | Rejected | Superseded |
| --- | --- | --- | --- |
| CasterWall, built-in, without chat | 3 | 0 | 6 |
| CasterWall, built-in, with chat | 3 | 0 | 0 |
| MultiTwitch, Chrome, without chat | 3 | 1 | 6 |
| MultiTwitch, Chrome, with chat | 3 | 1 | 8 |
| ViewGrid, WebKit, without chat | 1 | 5 | 10 |
| ViewGrid, WebKit, with chat | 1 | 4 | 5 |
| ViewGrid, Chrome, without chat | 3 | 1 | 0 |
| ViewGrid, Chrome, with chat | 2 | 3 | 0 |

- **Rejected:** 9 runs had a stopped stream, all of them ViewGrid in WebKit, and 4 of these also had too many ads. The other 6 had too many ads. 2 of the 15 also had too much load from other software.
- **Superseded:** 12 of the 35 had passed all rules. Round 1 started again twice and round 2 six times, 7 times because a channel went offline and once after a long pause.

### Changes during the test

- **Offline channels, changed after 39 runs with results existed.** The old rule could continue a round after a channel had gone offline. That cost MultiTwitch and ViewGrid runs and attempts, so it favoured CasterWall. Now the round starts again. Those 39 runs are superseded, and round 1 was measured again for every product.
- **Pauses:** the main session paused for 126 minutes, and round 2 then started again. The ViewGrid session paused for 12 minutes in round 1, which continued, and for 233 minutes after round 1. Round 2 had already begun, so it started again with new channels.
- **Time limit, main session:** 120 more minutes were allowed to complete round 3, decided before any run of rounds 2 and 3 that counts.
- **Time limit, ViewGrid session:** the limit of 3 hours was reached after round 1. Rounds 2 and 3 got a new limit of 3 hours, decided before any run of them that counts.
- **Check before measuring:** a stream that never starts in the WebKit window is noted and no longer ends the session. This was needed after one ViewGrid stream had not started. The rules for measured runs stayed the same.

## Data

| File | Content |
| --- | --- |
| [data/main/](data/main/) | Main session |
| [data/supplement/](data/supplement/) | ViewGrid session |
| `runs.csv` | One row per run, with its status and the reasons for a rejection |
| `streams.csv` | One row per stream: size, decoded picture, frames and ads, labelled Stream 1 to Stream 4 |
| `seconds.csv` | CPU, memory, other load and traffic for every second of measuring |
| [data/metadata.json](data/metadata.json) | Machine, versions, settings, rounds, rule changes and a description of every column |
| [build.py](build.py) | Draws the charts and prints the tables from the CSV files |

Every published figure uses only the runs with the status `accepted`.

MultiTwitch and ViewGrid belong to their owners. CasterWall is not affiliated with them or with Twitch.
