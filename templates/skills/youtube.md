---
tags: video, channel, subscription
aliases:
  list_subscriptions: my channels following
  list_channel_activities: new latest uploads
  get_video_transcript: summarize what said
---
# YouTube

- **"Anything new?":** `list_subscriptions` with the user's `channel_id` (page through all;
  their subscriptions must be public), then `list_channel_activities` for the channels that
  matter. Report title, channel and one line on why it may matter. Skip Shorts unless asked.
  Save the channel id in this skill once you know it.
- **Summaries:** `get_video_transcript`, then the key points with timestamps.
- `search_content` uses 100 of the 10,000 daily quota units; most other calls use 1.
