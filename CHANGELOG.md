# Changelog

What changed in each version of Tubcal, on computers and phones. Versions before 1.21.0
are on the [releases page](https://github.com/Shio-T0/Tubcal/releases).

## 1.25.0 (2027-01-01)

### Anime and Chat together

With both the Anime and Chat on your computer:

- Share an anime, a character, somebody who made it, a studio or an AniList profile in a conversation: press **Share**
  on its page, or the television beside where you write in Chat, which also searches. It arrives with its
  picture and a button to open it. An anime can be put on your planning list from there, and a profile followed.
- Watch anime together. **Watch together** on an anime's page sends an invitation to an encrypted conversation,
  with one person or a group, and the episode starts once somebody accepts. Others can join later.
- In a watch party everybody can pause, skip and choose another episode or another anime, and it happens for
  all. If the video stops to load for one person, the others wait, and can go on without them after 20 seconds.
- The party stays on while you're elsewhere in Tubcal. You can make the player small but not close it until you
  leave the party. Play something else and the others go on; **Return** brings you back to where they are.
- The player has a **Party** tab, with who's watching and the conversation's messages.
- The phone shows these as messages with a link to AniList. It can't join a watch party yet.

## 1.24.0 (2026-12-31)

### Calendar

- Calendar is a new module, on the computer and the phone: pick it in **Settings → Modules**. It shows your
  calendars together by day, week, month or year, or as a list, and you can switch each one off.
- It connects to Google Calendar, iCloud, Outlook, Notion Calendar, Fastmail, Nextcloud and any other server
  with CalDAV. It subscribes to calendars by their address too, Proton's shared ones among them. A
  calendar can also be without an account: it's then only on your computer, and on your phone if the two are
  linked.
- Write an event in one line, such as "dentist tuesday 3pm" or "choir every monday 19:30-21:00". You see what
  it was taken for before you add it. Drag events to move them or make them longer; every change
  can be undone. On the phone, hold an event to lift it, move it, then tap **Save**.
- Tasks, with or without a day. They sync with servers that keep tasks.
- Reminders ring in the corner of the window while Tubcal is open. On the phone they're notifications, which
  come with Tubcal closed too.
- Import calendar files (.ics), Google's export (.zip) and tables (.csv), and export yours. The phone can also
  open a calendar file from another app with Tubcal.
- An invitation in a mail shows whether you're free. You can answer it there, and invite people to events of
  your own.
- The Assistant can say what's on, find free time, and add, move or delete events, from a linked phone too. It
  shows you each change first and waits for your yes.

### On the computer

- **Settings → Appearance** has a slider for whiter grey text (darker, in the light colours). Each grey
  changes by as much as it needs to be easy to read, so the faintest change the most. The contrast
  each one has is shown under the slider.
- You can change the sidebar's width by dragging its edge. Dragged past its narrowest, only the
  rooms' icons stay: point at one for its name. Press the edge twice for the usual width.

### On the phone

- In a full-screen video, swiping on the left changes the phone's own brightness, together with the phone's
  slider: move one and the other follows. Android asks for your permission the first time. Without it, the
  change lasts until you leave full screen or pull down the notifications.
- **Settings → Player** has the player's settings: the quality on Wi-Fi and mobile data, what plays by
  itself, picture in picture and subtitles. They were there before, but no page led to them.

### Fixed

- On the phone, 0% brightness in a video is now as dark as the phone's own 0%, and the percentages are
  the phone's. Its slider no longer stays locked after you've changed the brightness in a video.
- Dragging a scroll bar moves the page with it. It used to jump back up as you dragged.
- You can drag the scroll bar of the list in Saved too.
- A menu with many entries, such as a long list of subtitles, opens right at its button. It used to leave a gap.

## 1.23.1 (2026-12-30)

### Calls

- You can call people in Chat, by voice or video, with one person or a group, and share your screen or
  a window. In an encrypted conversation the call is encrypted from end to end. These are
  the same calls as in Element Call, which Element X uses, on Matrix servers that offer them.
- Calls is a module of its own: pick it in **Settings → Modules**. Without it, Chat still
  tells you who's calling.
- An incoming call rings with a wind chime. You can answer, decline, or stop the ringing without telling
  anybody. **Settings → Chat → Ring for calls** turns the sound and the card off.
- Conversations with a call going on have a mark in the list. On the phone Chat shows this too,
  but you can't join from there yet.
- When somebody calls from an app whose calls Tubcal can't take, it tells you.

## 1.22.0 (2026-12-30)

### Read

- Read is now for manga and webtoons only, and works differently. Search finds titles on AniList,
  and when you open one, Read looks for it in your sources and tells you if none has it.
- You add the sources: lists other people make in the Aidoku format, a folder of your own on the
  computer, or files on the phone. Tubcal comes with no list. If several sources have a title, Read
  picks the best one and a menu has the others.
- A title's page is new. It has AniList's description, authors, dates, characters and related
  titles, with the chapters below, on the computer and on the phone.
- A source can only ask the open internet, not your router or other devices at home. A server of your
  own works once you type its address in the source's settings. A list can only update the sources
  that came from it.
- You can download chapters to read without a connection.
- The Assistant can tell you about any manga from AniList, and what's on your desk.
- Removed: MANGA Plus, WEBTOON, Royal Road, Archive of Our Own, Syosetu and Kakuyomu. Titles on your
  desk from those sites are looked up on AniList and keep your place. Web novels that AniList
  doesn't have leave your desk.

### On the computer

- Anime episodes can be upscaled with Anime4K, for cleaner and sharper lines, whatever size the
  video and the picture have. It's off until you turn it on, with the player's new button, the
  `u` key or **Settings → Anime → Upscaling**. If your graphics card is too slow for it, Tubcal
  turns it off and says so.

### Fixed

- Large P2P streams, such as films in 4K, play on Linux computers that keep temporary files
  in memory. They stopped at "Could not open this torrent". Tubcal now puts them in its
  cache folder on the disk while they play, and when there isn't enough room it says how
  much a stream needs.
- On Linux, `install.sh` can install the Phone module. It was missing from the list, and
  `--modules all` left it out.
- On the phone, a room's heading comes back when you scroll up to the top of a list. It
  stayed folded, and the list was refreshed instead.
- On the phone, dragging a video down makes it small. It stopped a little way down and
  stayed there. You can now start the drag on the play button too.
- On the phone, pages that can be pulled down to refresh no longer keep drawing while nothing
  moves, which used the battery.
- On the phone, Tubcal no longer stops responding while a long anime list loads. Changing
  rooms and tabs is quicker.
- On an anime profile, "What they watch most" and "How the list is divided" no longer touch.
  They now stand beside the bio with "In what form", and a bio longer than the three of
  them scrolls. In a narrow window "In what form" was missing.

## 1.21.0 (2026-12-29)

### Android

- Tubcal has a new Android app, for Android 10 or later. You pick its modules as you do on
  a computer, and it updates itself.
- It can link with Tubcal on your computer. The two then share what you follow and save and
  your place in what you watch and read, and the phone can use the Assistant. The computer
  needs the new Phone module for this.
- The new app doesn't update the old Tubcal for Android (0.7.0) or take over its data.
  They install side by side, and you can uninstall the old one.

### Films & Series

- Films is now Films & Series. Titles, streams and subtitles come from Stremio add-ons.
  Four come with Tubcal, and you can add others or switch any of them off.
- The player's side column lists episodes, streams and subtitles, by add-on. When an
  episode ends the next one starts, unless you turn that off in Settings.
- Your watchlist, ratings, places and add-on are kept.
- P2P film streams is now called P2P streams, and plays series too.
- Removed: the movie catalogue setting, streams from YTS, and the pages for people and
  decades.

### On the computer

- You can arrange the sidebar in groups: drag a room, right-click it, or use
  **Settings → Appearance → Sidebar**.
- Settings and messages are shorter. Longer explanations are behind an info icon.

### Fixed

- Playing a podcast no longer crashes Tubcal on a Mac.
- Long text in search bars and other one-line fields no longer runs over what's beside it.
- The list of sections in Settings scrolls when the window is too short for it.
