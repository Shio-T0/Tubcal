# Changelog

What changed in each version of Tubcal, on computers and phones. Versions before 1.21.0
are on the [releases page](https://github.com/Shio-T0/Tubcal/releases).

## 1.23.0 (2026-12-30)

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
