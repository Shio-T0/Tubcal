const icon = name => `<svg class="icon" aria-hidden="true"><use href="#i-${name}"/></svg>`;
const pad = n => String(n).padStart(2, '0');

// The showcase has one edition. The shorter recordings follow the site's theme.
const showcase = {
  name: 'Showcase', glyph: 'clapperboard',
  copy: 'See how to choose your modules, catch up on news and mail, and save something to watch later.',
  still: 'Tubcal’s Today view beside a mountain lake.',
  clip: 'An 80-second tour of Tubcal on desktop and Android.'
};
const rooms = [
  showcase,
  {
    name: 'Videos', glyph: 'monitor-play',
    copy: 'Follow YouTube channels, see new uploads and live streams, and resume unfinished videos.',
    still: 'Today features a train ride along the coast, with two videos to finish.',
    clip: 'Browse today’s featured uploads, open the Latest grid, then check watch history and return to Today.'
  },
  {
    name: 'Anime', glyph: 'tv',
    copy: 'See what airs this week, resume a series, and sync your progress with AniList.',
    still: 'The next episode of The Rooftops of Minato appears above four series in progress.',
    clip: 'Check this week’s airing schedule, then switch between series you’re watching and those you plan to start.'
  },
  {
    name: 'Films', glyph: 'film',
    copy: 'Keep a watchlist, ratings and a diary. Play films from your own folders or the Internet Archive.',
    still: 'Seven films on a watchlist with illustrated posters, release years and running times.',
    clip: 'Open Favourites, check the dates and ratings in the diary, then see viewing statistics and return to the watchlist.'
  },
  {
    name: 'Read', glyph: 'book-open',
    copy: 'Read manga, webtoons and novels from publishers and authors. Tubcal keeps your place and shows new chapters.',
    still: 'Your desk shows the chapter and page where you stopped in each of five books.',
    clip: 'Scroll past books in progress to new chapters, manga, webtoons and novels, then back to the top of the desk.'
  },
  {
    name: 'News', glyph: 'newspaper',
    copy: 'Read RSS, Atom and JSON feeds as a front page.',
    still: 'A story on Mashiko pottery leads The Afternoon Paper, with short headlines alongside.',
    clip: 'Scroll down the front page, check the latest stories, then open The Green Journal and return to the paper.'
  },
  {
    name: 'Mail', glyph: 'mail',
    copy: 'Read several accounts in one inbox, sorted into people, newsletters and notifications.',
    still: 'A letter from Hana about the pottery studio is open beside the inbox.',
    clip: 'Read a message about a train trip, open a library notification, then return to the invitation from Hana.'
  },
  {
    name: 'Saved', glyph: 'bookmark',
    copy: 'Bookmark videos, stories, films and books, add notes, and mark them done.',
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
const viewShot = document.querySelector('#view-shot');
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
  const action = playing ? 'Pause' : player.ended ? 'Replay' : player.currentTime ? 'Resume' : 'Play';
  playButton.innerHTML = icon(playing ? 'pause-fill' : 'play-fill') + action + ' video';
}

function setRoom(index) {
  currentRoom = index;
  const room = rooms[index];
  const isShowcase = room === showcase;
  const theme = document.documentElement.classList.contains('evening') ? 'dark' : 'light';
  const base = isShowcase ? 'assets/showcase' : `assets/desktop/${room.name.toLowerCase()}-${theme}`;
  if (player.hasAttribute('src')) {
    player.pause();
    player.removeAttribute('src');
    player.load();
  }
  player.hidden = clipError.hidden = true;
  watch.hidden = false;
  viewShot.hidden = isShowcase;
  watch.querySelector('.duration').hidden = !isShowcase;
  still.width = player.width = isShowcase ? 1920 : 1440;
  still.height = player.height = isShowcase ? 1080 : 900;
  still.src = base + (isShowcase ? '.jpg' : '.webp');
  still.alt = room.still;
  player.poster = still.src;
  player.setAttribute('aria-label', room.name + '. ' + room.clip);
  watch.setAttribute('aria-label', 'Play ' + room.name + '. ' + room.clip);
  player.dataset.src = base + '.mp4';
  clipError.querySelector('a').href = player.dataset.src;
  picker.selectedIndex = index;
  library.querySelectorAll('button').forEach((button, i) => button.setAttribute('aria-pressed', i === index));
  document.querySelector('#room-heading').textContent = room.name;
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
  if (event.metaKey || event.ctrlKey || event.shiftKey) return;
  if (rooms[currentRoom] !== showcase) setRoom(0);
  playClip();
});
for (const event of ['play', 'pause', 'ended', 'seeked']) player.addEventListener(event, updatePlayButton);
player.addEventListener('error', showError);
viewShot.addEventListener('click', () => {
  player.pause();
  const image = screenshot.querySelector('img');
  screenshot.querySelector('.caps span').textContent = rooms[currentRoom].name;
  image.src = still.src;
  image.alt = still.alt;
  screenshot.showModal();
  // Start at the content pane on narrow screens. The sidebar is 252px in the capture.
  shotScroll.scrollTo(shotScroll.clientWidth < 760 ? image.width * 252 / 1440 : 0, 0);
});
document.addEventListener('themechange', () => {
  if (rooms[currentRoom] !== showcase) setRoom(currentRoom);
});
setRoom(0);
