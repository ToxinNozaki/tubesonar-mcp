# TubeSonar: free YouTube research MCP server

[![CI](https://github.com/ToxinNozaki/tubesonar-mcp/actions/workflows/ci.yml/badge.svg)](https://github.com/ToxinNozaki/tubesonar-mcp/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/ToxinNozaki/tubesonar-mcp)](https://github.com/ToxinNozaki/tubesonar-mcp/releases/latest)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

![TubeSonar: YouTube research for Claude and other AI assistants](assets/banner.png)

**Ask your AI assistant what to make next on YouTube, and get an answer built on real numbers.**

TubeSonar is a small [MCP](https://modelcontextprotocol.io) server for keyword ideas, outlier videos, competitors, channel audits, comments and transcripts. It works with Claude Desktop, Claude Code, Cursor and any other MCP client. It is a free, open source alternative to the research side of tools like vidIQ and TubeBuddy.

- **Free.** No account, no credits, no paid plan, no server of ours in between.
- **Light.** One file of about 2.5 MB written in Rust. No Node, Python or database.
- **Easy on tokens.** All 18 tool definitions together take about 2,000 tokens, and answers are compact tables.
- **Private.** It talks to YouTube and nobody else. No tracking.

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

Then ask: *"Find outlier videos about retro gaming from channels under 100K subscribers."*

## The free API key

Part of TubeSonar works without any key. A free key from Google adds the rest. It takes about 2 minutes and needs no card.

1. [Create a project](https://console.cloud.google.com/projectcreate) in Google Cloud.
2. [Turn on the YouTube Data API v3](https://console.cloud.google.com/apis/library/youtube.googleapis.com) for it.
3. Under [Credentials](https://console.cloud.google.com/apis/credentials), choose **Create credentials > API key** and restrict it to the YouTube Data API v3.
4. Run `tubesonar key` and paste it, or paste it into the extension settings in Claude Desktop.

| | Without a key | With the free key |
|---|---|---|
| Keyword ideas, title scoring, transcripts, thumbnails | Yes | Yes |
| A channel's newest videos | 15 per format | 50, and 100 for audits and timing |
| A channel's most popular videos | 15 per format | 15 per format |
| Outliers across channels you name | Yes | Yes, with subscriber counts |
| Tracking title and thumbnail changes | Channels | Channels and videos, with growth |
| Search, topic outliers, keyword scores, competitors | Only videos it has already seen | All of YouTube |
| Comments, tags, sponsors, video stats | No | Yes |

### How much can I use it?

TubeSonar itself has no limits. Google gives every free key **100 YouTube-wide searches and 10,000 other lookups a day**. To make that last:

- Answers are saved, so asking the same thing again within a day costs nothing.
- Channel averages come from public feeds that do not count at all.
- When searches run out, TubeSonar searches the videos it has already seen instead of giving up, and says so.

## Tools

| Tool | What it does | Searches used |
|---|---|---|
| `keywords` | Ideas from live search suggestions, questions and long tail, with estimated demand and competition | 1 per scored keyword |
| `search` | Videos or channels, with views per hour | 1 |
| `outliers` | Videos far above their channel's usual views, by topic or across channels | 1 by topic, 0 for channels |
| `trending` | Fastest videos by views per hour, for a topic or YouTube's popular chart | 1 by topic, 0 for the chart |
| `channel` | Size, upload pace, typical views, estimated earnings | 0 |
| `channel_videos` | Newest or most popular videos with outlier scores | 0 |
| `similar_channels` | Competitors making the same kind of videos | 1 to 2 |
| `video` | Stats, tags, title score, outlier score for up to 10 videos | 0 |
| `comments` | Comments from a video, channel or topic, filtered to questions, requests or complaints | 0, or 1 by topic |
| `transcript` | Timestamped captions | 0 |
| `thumbnails` | Lets the assistant look at thumbnails | 0 |
| `score_titles` | Ranks title ideas and says what to fix | 0 |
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
tubesonar check     # everything you track, handy for a scheduled task
```

## What the numbers mean

Views, likes, comments, tags and subscriber counts come from YouTube. These are **TubeSonar estimates, not YouTube data**:

- **x (outlier score):** a video's views divided by the median of the channel's last 15 videos in the same format. Channels that usually get under 500 views count as 500, and anything past 100x shows as 100+.
- **Keyword demand and competition:** judged from the top 20 ranking videos: their views per day, how big their channels are, how many titles match and how new they are. YouTube does not publish search volume, so no tool outside YouTube has the true number.
- **Title score:** packaging rules such as length, keyword position and tension. It does not predict clicks.
- **Earnings:** typical ad rates by category and country. Real rates vary a lot.

What it cannot do: show click rate, retention or traffic sources (those are private to the channel owner), generate videos or images, post for you, or research TikTok and Instagram.

## Data and rules

- Everything is kept in `.tubesonar` in your home folder and nothing taken from YouTube is kept longer than 30 days. Delete the folder at any time.
- Your key is stored there as plain text, readable by your user account, and is only ever sent to Google.
- You use your own API key under [YouTube's API terms](https://developers.google.com/youtube/terms/developer-policies). They limit derived metrics and automated collection, so read them before you build a public or commercial product on this.
- Search suggestions come from the public address browsers use, which Google does not document and could change. Transcripts are fetched by yt-dlp only when you ask for one.

## Development

```bash
cargo test      # unit tests, plus the real program against a stand-in for YouTube
cargo clippy --all-targets -- -D warnings
```

| File | Purpose |
|---|---|
| `src/tools.rs` | The tools |
| `src/yt.rs` | YouTube's API, feeds and suggestions |
| `src/score.rs` | The math behind the estimates |
| `src/store.rs` | Cache, quota, library and watchlist |
| `src/mcp.rs`, `src/setup.rs` | The protocol and the installer |

Issues and pull requests are welcome. To uninstall, run `claude mcp remove tubesonar --scope user`, remove it from your client's settings, and delete `.tubesonar`.

## License

[MIT](LICENSE). TubeSonar is an independent project and is not affiliated with YouTube, Google, vidIQ or TubeBuddy.
