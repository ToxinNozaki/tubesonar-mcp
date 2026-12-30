# TubeSonar: free YouTube research app and MCP server

[![CI](https://github.com/ToxinNozaki/tubesonar-mcp/actions/workflows/ci.yml/badge.svg)](https://github.com/ToxinNozaki/tubesonar-mcp/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/ToxinNozaki/tubesonar-mcp)](https://github.com/ToxinNozaki/tubesonar-mcp/releases/latest)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

![TubeSonar: YouTube research for Claude and other AI assistants](assets/banner.png)

**Find the videos that beat their own channel, then work out why.**

TubeSonar finds outlier videos, keywords, competitors and what viewers ask for, and checks how a channel is really doing. Use it in your browser, or let Claude, Cursor or any other [MCP](https://modelcontextprotocol.io) client do the digging. It is a free, open source alternative to the research side of tools like vidIQ and TubeBuddy.

**[See the website](https://toxinnozaki.github.io/tubesonar-mcp/)** for a tour and a comparison.

- **Free.** No account, no credits, no paid plan, no server of ours in between.
- **Works with or without AI.** `tubesonar app` opens the whole thing in your browser.
- **Light.** One file of about 2 MB written in Rust. No Node, Python or database.
- **Easy on tokens.** All 19 tool definitions together take about 2,000 tokens, and answers are compact tables.
- **Private.** It talks to Google and YouTube, and asks GitHub once a day if there is a new version. No tracking.
- **Honest.** Estimates are labelled, predictions are graded, and numbers that failed our tests were removed.

![The TubeSonar app showing keyword ideas](docs/app.webp)

## Install

### Claude Desktop: one click

1. Download [**tubesonar.mcpb**](https://github.com/ToxinNozaki/tubesonar-mcp/releases/latest/download/tubesonar.mcpb) (Windows for now).
2. Double click it, or drag it into Claude Desktop under **Settings > Extensions**.
3. Click **Install**. The API key field is optional.

### Everything else: one command

This also sets up Claude Desktop, Claude Code and Cursor if you have them.

**Windows** (PowerShell)

```powershell
irm https://raw.githubusercontent.com/ToxinNozaki/tubesonar-mcp/main/install.ps1 | iex
```

**Linux** (and macOS once its download is on the [releases page](https://github.com/ToxinNozaki/tubesonar-mcp/releases/latest), until then use Cargo below)

```bash
curl -fsSL https://raw.githubusercontent.com/ToxinNozaki/tubesonar-mcp/main/install.sh | sh
```

<details>
<summary>Other ways: Cargo, or by hand</summary>

```bash
cargo install --git https://github.com/ToxinNozaki/tubesonar-mcp
tubesonar setup
```

Or download the file for your system from the [releases](https://github.com/ToxinNozaki/tubesonar-mcp/releases/latest) and add it to your client:

```json
{
  "mcpServers": {
    "tubesonar": { "command": "/full/path/to/tubesonar", "args": ["serve"] }
  }
}
```

</details>

Then run `tubesonar app`, or ask your assistant: *"Find outlier videos about retro gaming from channels under 100K subscribers."*

## The free API key

Part of TubeSonar works without any key. A free key from Google adds the rest. It takes about 2 minutes and needs no card.

1. [Create a project](https://console.cloud.google.com/projectcreate) in Google Cloud.
2. [Turn on the YouTube Data API v3](https://console.cloud.google.com/apis/library/youtube.googleapis.com) for it.
3. Under [Credentials](https://console.cloud.google.com/apis/credentials), choose **Create credentials > API key** and restrict it to the YouTube Data API v3.
4. Run `tubesonar key` and paste it, or paste it into the extension settings in Claude Desktop.

| | Without a key | With the free key |
|---|---|---|
| Keyword ideas, transcripts, thumbnails | Yes | Yes |
| A channel's newest videos | 15 per format | 50, and 100 for audits and timing |
| A channel's most popular videos | 15 per format | 15 per format |
| Outliers across channels you name | Yes | Yes, with subscriber counts |
| Tracking title and thumbnail changes | Channels | Channels and videos, with growth |
| Search, topic outliers, keyword scores, competitors | Only videos it has already seen | All of YouTube |
| Comments, tags, sponsors, video stats | No | Yes |

### How much can I use it?

TubeSonar itself has no limits. Google gives every free key **100 YouTube-wide searches and 10,000 other lookups a day**. To make that last:

- Answers are saved, so asking the same thing again within a day costs nothing.
- Channel averages come from public feeds that do not count at all. If YouTube asks TubeSonar to slow down, it stops using them for ten minutes and uses your lookups instead.
- `outliers` with `free` checks only channels it has seen before, without using a search.
- When searches run out, TubeSonar searches the videos it has already seen instead of giving up, and says so.

## Your own channel

This part is in beta: it is tested against a stand-in for Google, and still needs time on real channels.

It shows your private numbers: click rate, retention and traffic, and says for each video whether to fix the title and thumbnail or the opening. Google only gives these to the channel's owner, so you sign in through a Google app that belongs to you. TubeSonar can read and nothing else.

1. In the same Google Cloud project, turn on the [YouTube Analytics API](https://console.cloud.google.com/apis/library/youtubeanalytics.googleapis.com) and the [YouTube Reporting API](https://console.cloud.google.com/apis/library/youtubereporting.googleapis.com).
2. Under [Credentials](https://console.cloud.google.com/apis/credentials), choose **Create credentials > OAuth client ID**, then **Desktop app**. If Google asks whether an AI agent will use this client, say yes.
3. Download the JSON file it offers. Leave it in your Downloads folder.
4. On the [Audience page](https://console.cloud.google.com/auth/audience), press **Publish app**. Otherwise Google signs you out every 7 days.
5. Run `tubesonar login`. Google will warn that the app is not verified. That is your own app, so choose Advanced and continue.

Three more tools then appear: `my_channel`, `my_retention` and `my_traffic`. Click rates take up to 48 hours to arrive the first time. `tubesonar logout` signs out and deletes the login.

## Tools

| Tool | What it does | Searches used |
|---|---|---|
| `keywords` | Ideas from live search suggestions, questions and long tail, with estimated demand and competition | 1 per scored keyword |
| `search` | Videos or channels, with views per hour | 1 |
| `outliers` | Videos far above their channel's usual views, by topic or across channels | 1 by topic, 0 for channels |
| `niche` | What wins in a niche: typical views, best length, shared phrases, small channels that broke through | 2 to 4 |
| `predict` | First week views for a channel's next video, and how often past guesses were right | 0 |
| `trending` | Fastest videos by views per hour, for a topic or YouTube's popular chart | 1 by topic, 0 for the chart |
| `channel` | Size, upload pace, typical views, estimated earnings | 0 |
| `channel_videos` | Newest or most popular videos with outlier scores | 0 |
| `similar_channels` | Competitors making the same kind of videos | 1 to 2 |
| `video` | Stats, tags, outlier score for up to 10 videos | 0 |
| `comments` | Comments from a video, channel or topic, filtered to questions, requests or complaints | 0, or 1 by topic |
| `transcript` | Timestamped captions | 0 |
| `thumbnails` | Lets the assistant look at thumbnails | 0 |
| `best_time` | Days and hours when a channel's uploads did best | 0 |
| `audit` | Last 30 days against the 30 before, best and worst videos, what to fix | 0 |
| `earnings` | Estimated ad earnings for a number of views | 0 |
| `sponsors` | Brands in recent descriptions and paid promotion labels | 0 |
| `track` | Watches channels and videos for growth, new uploads and title or thumbnail changes | 0 |
| `status` | What is left today and whether the key works | 0 |

There are also three ready-made prompts: `video_ideas`, `package_video` and `channel_review`.

Transcripts need [yt-dlp](https://github.com/yt-dlp/yt-dlp): `winget install yt-dlp`, `brew install yt-dlp` or `pipx install yt-dlp`.

### Without an assistant

Every tool runs in a terminal too:

```bash
tubesonar call outliers topic="retro gaming" max_subs=100000
tubesonar call audit channel=@MrBeast
tubesonar app       # the same tools with a screen
tubesonar update    # get the newest version
tubesonar check     # everything you track, handy for a scheduled task
```

## What the numbers mean

Views, likes, comments, tags and subscriber counts come from YouTube. These are **TubeSonar estimates, not YouTube data**:

- **x (outlier score):** a video's views divided by the median of the channel's last 15 videos in the same format. Channels that usually get under 500 views count as 500, and anything past 100x shows as 100+.
- **Keyword demand and competition:** judged from the top 20 ranking videos: their views per day, how big their channels are, how many titles match and how new they are. YouTube does not publish search volume, so no tool outside YouTube has the true number.
- **Predictions:** the middle half of how the channel's recent uploads did in a week. Each one is saved and checked when the week is over, and `predict` shows the hit rate.
- **No title score.** We built one and tested it on 1,688 videos: it had no connection with views (0.06 for long videos and -0.05 for Shorts, where 0 is luck and 1 is perfect). `niche` only mentions a title pattern when it also holds up on channels it was not learned from. Run `tubesonar backtest` to repeat the test on your own library.
- **Earnings:** typical ad rates by category and country. Real rates vary a lot.

What it cannot do: show another channel's click rate, retention or traffic sources, generate videos or images, post for you, or research TikTok and Instagram.

## Data and rules

- Everything is kept in `.tubesonar` in your home folder and nothing taken from YouTube is kept longer than 30 days. Delete the folder at any time.
- Your key and login are stored there and only ever sent to Google. On Windows they are encrypted for your user account. Elsewhere they are plain files that only your user account can read.
- The app runs on your own computer and answers only its own page, not other websites or other computers.
- Set `TUBESONAR_UPDATE_CHECK=off` to stop the daily check for a new version.
- You use your own API key under [YouTube's API terms](https://developers.google.com/youtube/terms/developer-policies). They limit derived metrics and automated collection, so read them before you build a public or commercial product on this.
- Search suggestions come from the public address browsers use, which Google does not document and could change. Transcripts are fetched by yt-dlp only when you ask for one.

## Development

```bash
cargo test      # unit tests, plus the real program against a stand-in for YouTube
cargo clippy --all-targets -- -D warnings
```

| File | Purpose |
|---|---|
| `src/tools.rs`, `src/more.rs` | The tools |
| `src/app.rs`, `src/app.html` | The app in your browser |
| `src/owner.rs`, `src/secret.rs` | Signing in to your own channel, and keeping secrets |
| `src/yt.rs` | YouTube's API, feeds and suggestions |
| `src/score.rs` | The math behind the estimates |
| `src/store.rs` | Cache, quota, library and watchlist |
| `src/mcp.rs`, `src/setup.rs`, `src/update.rs` | The protocol, the installer and updates |
| `docs/` | The website |

Issues and pull requests are welcome. To uninstall, run `claude mcp remove tubesonar --scope user`, remove it from your client's settings, and delete `.tubesonar`.

## License

[MIT](LICENSE). The website uses [Schibsted Grotesk](https://github.com/schibsted/schibsted-grotesk) under the SIL Open Font License. TubeSonar is an independent project and is not affiliated with YouTube, Google, vidIQ or TubeBuddy.
