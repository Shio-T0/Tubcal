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

// The Android preview uses a local sample library.
const items = {
  coast: {
    title: 'A slow train along the coast of Kamakura', source: 'Still Journey', art: 'coast',
    meta: '18:42',
    text: 'A summer ride on the Enoden line, with the windows open to the sound of the sea.',
    slides: ['coast', 'window', 'fuji', 'town']
  },
  temple: {
    title: 'Before Kyoto wakes up', source: 'Morning Walks', art: 'temple',
    meta: '24:10',
    text: 'Climb the stone steps before the first visitors arrive. Listen to the leaves moving high above the trail.',
    slides: ['temple', 'cat', 'potter', 'town']
  },
  clay: {
    title: 'From a lump of clay to a tea bowl', source: 'Studio Nami', art: 'potter',
    meta: '12:05',
    text: 'A morning at the wheel with a potter in Mashiko, making a bowl for the first tea of the day.',
    slides: ['potter', 'temple', 'town']
  },
  cat: {
    title: 'A day in the life of Mikan', source: 'At Home', art: 'cat',
    meta: '08:36',
    text: 'A sunny windowsill and the garden beyond it, as seen by a very sleepy cat.',
    slides: ['cat', 'temple', 'cat']
  },
  lights: {
    title: 'Rainy streets at blue hour', source: 'Morning Walks', art: 'town',
    meta: '31:27',
    text: 'Follow the lanterns down a side street and into the old shopping district after the rain.',
    slides: ['town', 'tram', 'town']
  },
  window: {
    title: 'A window on the Pacific', source: 'Window Seat', art: 'window',
    meta: '42:03',
    text: 'An afternoon in the last carriage, watching the coastline pass by.',
    slides: ['window', 'coast', 'fuji']
  },
  rooftops: {
    title: 'The rooftops of Minato', source: 'Episode 7 of 12', meta: '24 min', art: 'anime',
    text: 'Every morning, Sora delivers a letter across the tiled roofs of a little seaside town. Today, the letter is for him.'
  },
  july: {
    title: 'A house in July', source: 'Episode 3 of 10', meta: '22 min', art: 'cottage',
    text: 'The first guests of summer are about to arrive, but there is still a field of flowers to cross.'
  }
};

const detail = document.querySelector('#detail');
const detailBody = document.querySelector('#detail-body');
const picture = art => `<span aria-hidden="true" class="art ${art}"></span>`;

function card(id) {
  const item = items[id];
  return `<button class="tile" data-open="${id}" title="${item.title}" aria-label="${item.title} · ${item.source}">
    <span class="cover">${picture(item.art)}<small>${item.meta}</small></span>
    <strong>${item.title}</strong><span>${item.source}</span>
  </button>`;
}

// The Android tabs are different screens, with their own reading sources.
const phoneTabs = [
  ['Today', 'newspaper', 'Open a daily edition drawn from your subscriptions. Read the lead story or look back through earlier issues.'],
  ['Watch', 'clapperboard', 'Browse channels while a video plays above the tabs. In the app, double-tap to seek or hold for double speed.'],
  ['Anime', 'tv', 'See the next episode and how much time you need to catch up. Long-press a show in the app to change its shelf.'],
  ['Read', 'radio', 'Browse Hacker News, Reddit, and GitHub. Open a story or jump straight into its discussion.'],
  ['More', 'layout-grid', 'Find Saved, watch history, and your queue. Use Settings in the app to choose a theme and style your subtitles.']
];

function showPhone(index) {
  document.querySelectorAll('[data-phone]').forEach(button => button.setAttribute('aria-pressed', Number(button.dataset.phone) === index));
  document.querySelector('#phone-description').textContent = phoneTabs[index][2];
  const screen = document.querySelector('#screen');
  let content = '';
  if (index === 0) {
    content = `<div class="caps">Sunday, June 14</div><h3>The Edition</h3>
      <button data-open="coast" class="lead">
        ${picture('coast')}<span class="caps">Watch · Still Journey</span>
        <strong>By the sea on the slow train to Kamakura</strong>
        <span>A ride along the Enoden line, with the windows open to the sound of the sea.</span>
      </button><div class="brief">In brief</div>${phoneRow('clay')}`;
  } else if (index === 1) {
    content = `<h3>Watch</h3><div class="faces">${['coast','temple','clay','cat','window'].map(id =>
      `<button data-open="${id}" aria-label="${items[id].source}">${picture(items[id].art)}</button>`).join('')}</div>
      <div class="brief">For you</div>${card('lights')}${phoneRow('cat')}`;
  } else if (index === 2) {
    content = `<h3>Anime</h3><div class="brief">Watching · 46 min to catch up</div>${card('rooftops')}${card('july')}`;
  } else if (index === 3) {
    content = `<h3>Read</h3><div class="brief">Hacker News</div>
      ${['A pocket field guide to local trains', 'What happens inside a wood-fired kiln?', 'Show HN: a map of old streetcar lines', 'Building a clock that follows sunrise'].map((title, i) =>
        `<button class="discussion" data-discussion="${i}">${title}<small>${164 - i * 32} points · ${34 - i * 7} comments</small></button>`).join('')}`;
  } else {
    content = `<h3>More</h3><div class="brief">Saved</div>
      <p>Bookmarks on this phone</p>${phoneRow('cat')}${phoneRow('lights')}<div class="brief">History</div>${phoneRow('temple')}`;
  }
  screen.innerHTML = content;
  screen.scrollTop = 0;
}

document.querySelector('#phone-tabs').innerHTML = phoneTabs.map(([name, glyph], i) =>
  `<button data-phone="${i}">${icon(glyph)}${name}</button>`).join('');
document.querySelector('#phone-options').innerHTML = phoneTabs.map(([name], i) =>
  `<button data-phone="${i}">${name}</button>`).join('');
function phoneRow(id) {
  const item = items[id];
  return `<button class="phone-row" data-open="${id}">${picture(item.art)}<span>${item.title}<small>${item.source}</small></span></button>`;
}
showPhone(0);

const comments = [
  'I keep a paper timetable in my bag. It’s surprising how many short branch lines you find when you unfold the whole map.',
  'The position of a bowl in the kiln can change its colour entirely. The ones closest to the flame tell the best stories.',
  'I found a line on this map that used to run outside my grandmother’s house. The stop is still there.',
  'I would love a version that also shows the length of the day. Here in winter you can see it change week by week.'
];
document.querySelector('#mobile').addEventListener('click', event => {
  const button = event.target.closest('button');
  if (!button) return;
  if (button.dataset.open) openItem(button.dataset.open);
  if ('phone' in button.dataset) showPhone(+button.dataset.phone);
  if ('discussion' in button.dataset) {
    detailBody.innerHTML = `<div class="caps">Sample discussion</div><h2 id="detail-title">${button.firstChild.textContent}</h2>
      <p>${comments[button.dataset.discussion]}</p>`;
    detail.showModal();
  }
});

// Open short photo sequences for videos, and excerpts for everything else.
let slideTimer;
function openItem(id) {
  const item = items[id];
  const slides = item.slides;
  detailBody.innerHTML = `
    <div class="caps">${slides ? 'Photo preview' : 'Library preview'}</div>
    <h2 id="detail-title">${item.title}</h2>
    <div id="still">${picture(item.art)}</div>
    <div class="detail-controls">
      ${slides ? `<button id="pause" class="round" aria-label="Pause preview">${icon('pause-fill')}</button>
      <progress max="${slides.length * 3}" value="0" aria-label="Photo preview playback"></progress>` : ''}
      <span>${item.source}</span>
    </div>
    <p>${item.text}</p>`;
  detail.showModal();
  if (!slides) return;
  const pause = document.querySelector('#pause');
  const progress = detailBody.querySelector('progress');
  const still = document.querySelector('#still');
  let frame = 0;
  let playing = true;
  function setPlaying(play) {
    playing = play;
    pause.innerHTML = icon(play ? 'pause-fill' : 'play-fill');
    pause.setAttribute('aria-label', play ? 'Pause preview' : 'Play preview');
  }
  pause.addEventListener('click', () => {
    if (progress.value >= progress.max) {
      progress.value = frame = 0;
      still.innerHTML = picture(slides[frame]);
    }
    setPlaying(!playing);
  });
  slideTimer = setInterval(() => {
    if (!playing) return;
    progress.value += .1;
    const next = Math.floor(progress.value / 3);
    if (next === slides.length) setPlaying(false);
    else if (frame !== next) {
      frame = next;
      still.innerHTML = picture(slides[frame]);
    }
  }, 100);
}
detail.addEventListener('close', () => {
  clearInterval(slideTimer);
  detailBody.replaceChildren();
});
