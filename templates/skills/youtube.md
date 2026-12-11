# YouTube

- **"Anything new?":** `list_subscriptions` with my `channel_id` (all pages; my
  subscriptions must be public), then `list_channel_activities` for the channels that
  matter. Title, channel, and a line on why it's worth watching. No Shorts.
  Once you know my channel id, write it in these notes.
- **"What does it say?":** `get_video_transcript`, then the answer first, then key points
  with timestamps. Say so if there's no transcript; don't guess from the title.
- **Quota:** `search_content` uses 100 of 10,000 units a day, most others 1.
