const icon = name => `<svg class="icon" aria-hidden="true"><use href="#i-${name}"/></svg>`;
const pad = n => String(n).padStart(2, '0');

// Each section has a screenshot and a silent recording from both desktop themes.
const rooms = [
  {
    name: 'Videos', glyph: 'monitor-play', heading: 'Your channels, in one place.',
    copy: 'Follow YouTube channels by handle or link. See what’s new, check live streams, or finish a video you started yesterday.',
    still: 'Today features a train ride along the coast, with two videos to finish.',
    clip: 'Browse today’s featured uploads, open the Latest grid, then check watch history and return to Today.'
  },
  {
    name: 'Anime', glyph: 'tv', heading: 'Keep up with every episode.',
    copy: 'Check what airs this week, pick up a series where you left off, and connect AniList to keep your watchlist up to date.',
    still: 'The next episode of The Rooftops of Minato appears above four series in progress.',
    clip: 'Check this week’s airing schedule, then switch between series you’re watching and those you plan to start.'
  },
  {
    name: 'Films', glyph: 'film', heading: 'Something for tonight.',
    copy: 'Keep a watchlist, record your favourites, and look back at a year of films in your diary. Play films from your own folders or the Internet Archive.',
    still: 'Seven films on a watchlist with illustrated posters, release years and running times.',
    clip: 'Open Favourites, check the dates and ratings in the diary, then see viewing statistics and return to the watchlist.'
  },
  {
    name: 'Read', glyph: 'book-open', heading: 'Back to the right chapter.',
    copy: 'Read manga, webtoons, and novels from publishers and authors. Your desk keeps your place and shows new chapters as they arrive.',
    still: 'Your desk shows the chapter and page where you stopped in each of five books.',
    clip: 'Scroll past books in progress to new chapters, manga, webtoons and novels, then back to the top of the desk.'
  },
  {
    name: 'News', glyph: 'newspaper', heading: 'A front page you choose.',
    copy: 'Add RSS, Atom, or JSON feeds. Read each article in a clean layout, with stories that stay in place as you work through the paper.',
    still: 'A story on Mashiko pottery leads The Afternoon Paper, with short headlines alongside.',
    clip: 'Scroll down the front page, check the latest stories, then open The Green Journal and return to the paper.'
  },
  {
    name: 'Mail', glyph: 'mail', heading: 'A little room for letters.',
    copy: 'Bring your inboxes together. Tubcal separates people, newsletters, and notifications, so it’s easy to find a note from a friend.',
    still: 'A letter from Hana about the pottery studio is open beside the inbox.',
    clip: 'Read a message about a train trip, open a library notification, then return to the invitation from Hana.'
  },
  {
    name: 'Saved', glyph: 'bookmark', heading: 'Keep something for later.',
    copy: 'Bookmark a video, a story, a film, or a book. Add a note to each one and mark it done when you finish.',
    still: 'A saved video of Mount Fuji with a note about the sunrise and a list of other bookmarks.',
    clip: 'Select a saved article, an anime series and a film to read their notes, then return to the video.'
  }
];

const library = document.querySelector('#library');
const picker = document.querySelector('#section-picker');
const watch = document.querySelector('#watch');
const still = watch.querySelector('img');
const player = document.querySelector('#recording');
const playButton = document.querySelector('#play-clip');
const clipError = document.querySelector('#clip-error');
const screenshot = document.querySelector('#screenshot');
const shotScroll = screenshot.querySelector('.shot-scroll');
let currentRoom = 0;

for (const [index, { name, glyph }] of rooms.entries()) {
  const button = document.createElement('button');
  button.innerHTML = icon(glyph) + name;
  button.addEventListener('click', () => setRoom(index));
  library.append(button);
  picker.add(new Option(name, index));
}
picker.addEventListener('change', () => setRoom(picker.selectedIndex));
document.querySelectorAll('[data-step]').forEach(button => {
  button.addEventListener('click', () => setRoom((currentRoom + Number(button.dataset.step) + rooms.length) % rooms.length));
});

function updatePlayButton() {
  const playing = !player.paused && !player.ended;
  const label = playing ? 'Pause clip' : player.ended ? 'Replay clip' : player.currentTime ? 'Resume clip' : 'Play clip';
  playButton.innerHTML = icon(playing ? 'pause-fill' : 'play-fill') + label;
}

function setRoom(index) {
  currentRoom = index;
  const room = rooms[index];
  const theme = document.documentElement.classList.contains('evening') ? 'dark' : 'light';
  const base = `assets/desktop/${room.name.toLowerCase()}-${theme}`;
  if (player.hasAttribute('src')) {
    player.pause();
    player.removeAttribute('src');
    player.load();
  }
  player.hidden = clipError.hidden = true;
  watch.hidden = false;
  still.src = base + '.webp';
  still.alt = room.still;
  player.poster = still.src;
  player.setAttribute('aria-label', room.name + '. ' + room.clip);
  watch.setAttribute('aria-label', 'Play ' + room.name + ' clip. ' + room.still);
  player.dataset.src = base + '.mp4';
  clipError.querySelector('a').href = player.dataset.src;
  picker.selectedIndex = index;
  library.querySelectorAll('button').forEach((button, i) => button.setAttribute('aria-pressed', i === index));
  document.querySelector('#room-heading').textContent = room.heading;
  document.querySelector('#room-copy').textContent = room.copy;
  document.querySelector('#step').textContent = pad(index + 1) + ' / ' + pad(rooms.length);
  updatePlayButton();
}

function showError() {
  if (!player.hasAttribute('src')) return;
  player.hidden = true;
  watch.hidden = clipError.hidden = false;
  updatePlayButton();
}

function playClip() {
  // Leave the video source unset until a visitor asks to watch this section.
  if (!player.hasAttribute('src') || player.error) player.src = player.dataset.src;
  const focused = document.activeElement === watch;
  watch.hidden = clipError.hidden = true;
  player.hidden = false;
  if (focused) player.focus({ preventScroll: true });
  player.play().catch(error => {
    if (error.name !== 'AbortError') showError();
  });
}

playButton.addEventListener('click', () => player.paused ? playClip() : player.pause());
watch.addEventListener('click', playClip);
document.querySelector('.tour-link').addEventListener('click', event => {
  if (!event.metaKey && !event.ctrlKey && !event.shiftKey) playClip();
});
for (const event of ['play', 'pause', 'ended', 'seeked']) player.addEventListener(event, updatePlayButton);
player.addEventListener('error', showError);
document.querySelector('#view-shot').addEventListener('click', () => {
  player.pause();
  const image = screenshot.querySelector('img');
  screenshot.querySelector('.caps span').textContent = rooms[currentRoom].name;
  image.src = still.src;
  image.alt = still.alt;
  screenshot.showModal();
  // Start at the content pane on narrow screens. The sidebar is 252px in the capture.
  shotScroll.scrollTo(shotScroll.clientWidth < 760 ? image.width * 252 / 1440 : 0, 0);
});
document.addEventListener('themechange', () => setRoom(currentRoom));
setRoom(0);
