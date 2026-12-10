---
tags: video, channel, subscription
aliases:
  list_subscriptions: my channels following
  list_channel_activities: new latest uploads
  get_video_transcript: summarize what said
---
# YouTube

- **"Anything new?":** `list_subscriptions` with `mine: true` (page through all), then
  `list_channel_activities` for channels with new items. Report title, channel, length and
  one line on why it may matter. Skip Shorts and livestream replays unless asked.
- **Summaries:** `get_video_transcript`, then the key points with timestamps.
- `search_content` uses 100 of the 10,000 daily quota units; most other calls use 1.
