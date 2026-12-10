---
tags: calendar, event, meeting, schedule
aliases:
  manage_event: book create move cancel
  get_events: agenda today tomorrow week
  query_freebusy: free busy available slot
---
# Calendar

Calendar tools live in the Google services (`google-personal`, `google-work`).

- **Reading:** `get_events` with explicit start and end times including the time zone.
  For "my day", merge all accounts in time order and point out clashes.
- **Finding a slot:** check `query_freebusy` on every account, since a free slot on one
  may be taken on another.
- **Changing:** before `manage_event`, say exactly what will happen: account, title, date
  with weekday, start-end, guests. Guests get emailed, so never add one unasked.
