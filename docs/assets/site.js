const root = document.documentElement;
const menu = document.querySelector('#menu');
const navigation = document.querySelector('#navigation');

function setMenu(open) {
  navigation.classList.toggle('open', open);
  menu.setAttribute('aria-expanded', open);
  menu.querySelector('use').setAttribute('href', open ? '#i-x' : '#i-menu');
}

menu.addEventListener('click', event => {
  const open = !navigation.classList.contains('open');
  setMenu(open);
  if (open && event.detail === 0) navigation.querySelector('a').focus();
});
document.addEventListener('click', event => {
  if (!menu.contains(event.target)) setMenu(false);
});
document.addEventListener('keydown', event => {
  if (event.key === 'Escape' && navigation.classList.contains('open')) {
    setMenu(false);
    menu.focus();
  }
});
document.querySelector('.mast').addEventListener('focusout', event => {
  if (!event.currentTarget.contains(event.relatedTarget)) setMenu(false);
});

function setEvening(evening) {
  root.classList.toggle('evening', evening);
  document.querySelector('meta[name=theme-color]').content = evening ? '#1b1e22' : '#faf8f2';
  document.querySelectorAll('.theme').forEach(button => {
    button.setAttribute('aria-pressed', evening);
    button.title = evening ? 'Switch to daylight' : 'Switch to evening';
    button.querySelector('use').setAttribute('href', evening ? '#i-sun' : '#i-moon');
  });
  document.dispatchEvent(new Event('themechange'));
}

try { setEvening(localStorage.getItem('tubcal.evening') === 'true'); } catch {}
document.querySelectorAll('.theme').forEach(button => {
  button.addEventListener('click', () => {
    setEvening(!root.classList.contains('evening'));
    try { localStorage.setItem('tubcal.evening', root.classList.contains('evening')); } catch {}
  });
});

// Two independent swells of filtered noise. No sound is created until requested.
const sound = document.querySelector('#sound');
let lake;
function createLake() {
  const context = new AudioContext();
  const level = context.createGain();
  level.gain.value = 0;
  level.connect(context.destination);

  for (const [cutoff, period] of [[420, 9.5], [1150, 6.7]]) {
    const buffer = context.createBuffer(2, context.sampleRate * 7, context.sampleRate);
    for (let channel = 0; channel < 2; channel++) {
      const samples = buffer.getChannelData(channel);
      for (let i = 0; i < samples.length; i++) samples[i] = Math.random() * 2 - 1;
    }
    const noise = context.createBufferSource();
    noise.buffer = buffer;
    noise.loop = true;
    const filter = context.createBiquadFilter();
    filter.type = 'lowpass';
    filter.frequency.value = cutoff;
    const swell = context.createGain();
    swell.gain.value = 0.6;
    const wave = context.createOscillator();
    wave.frequency.value = 1 / period;
    const depth = context.createGain();
    depth.gain.value = 0.34;
    wave.connect(depth).connect(swell.gain);
    noise.connect(filter).connect(swell).connect(level);
    noise.start();
    wave.start();
  }
  return { context, level };
}

if (!window.AudioContext) {
  sound.hidden = document.querySelector('.divider').hidden = true;
}
let suspendTimer;
sound.addEventListener('click', async () => {
  lake ??= createLake();
  const { context, level } = lake;
  const play = sound.getAttribute('aria-pressed') !== 'true';
  clearTimeout(suspendTimer);
  if (play) await context.resume();
  level.gain.setTargetAtTime(play ? 0.15 : 0, context.currentTime, play ? .6 : .1);
  if (!play) suspendTimer = setTimeout(() => context.suspend(), 700);
  sound.setAttribute('aria-pressed', play);
  sound.title = play ? 'Pause lake sounds' : 'Play lake sounds';
  sound.lastElementChild.textContent = play ? 'Sound on' : 'Sound off';
});

const downloadDialog = document.querySelector('#download');
// GitHub's "latest" is the split Android release. Desktop builds are separately
// tagged and a tag can exist before its installers have finished building.
async function updateInstallers() {
  const url = 'https://api.github.com/repos/Shio-T0/Tubcal/releases?per_page=20';
  const releases = 'https://github.com/Shio-T0/Tubcal/releases';
  try {
    const response = await fetch(url, { referrerPolicy: 'no-referrer' });
    if (!response.ok) return;
    const builds = (await response.json())
      .filter(build => !build.draft && !build.prerelease && /^desktop-v\d+\.\d+\.\d+$/.test(build.tag_name))
      .sort((a, b) => b.tag_name.localeCompare(a.tag_name, 'en', { numeric: true }));
    if (!builds.length) return;
    for (const link of downloadDialog.querySelectorAll('[data-asset]')) {
      const file = link.dataset.asset;
      const build = builds.find(b => b.assets.some(asset => asset.name === file && asset.state === 'uploaded'));
      if (!build) continue;
      link.href = releases + '/download/' + build.tag_name + '/' + file;
      link.querySelector('span').textContent = build.tag_name.slice(8) + ' · ' + file.slice(file.lastIndexOf('.'));
    }
    document.querySelector('#desktop-download .text-link').href = releases + '/tag/' + builds[0].tag_name;
  } catch {
    // The static links stay usable if GitHub is unreachable or rate limited.
  }
}
downloadDialog.addEventListener('toggle', updateInstallers, { once: true });

function selectPlatform(platform) {
  downloadDialog.querySelectorAll('[data-platform]').forEach(button => {
    const chosen = button.dataset.platform === platform;
    button.setAttribute('aria-pressed', chosen);
    document.querySelector('#' + button.dataset.platform + '-download').hidden = !chosen;
  });
}
document.querySelectorAll('[data-download]').forEach(link => {
  link.addEventListener('click', event => {
    if (event.metaKey || event.ctrlKey || event.shiftKey) return;
    event.preventDefault();
    selectPlatform(link.dataset.download || (/Android/i.test(navigator.userAgent) ? 'android' : 'desktop'));
    downloadDialog.showModal();
  });
});
downloadDialog.querySelectorAll('[data-platform]').forEach(button => {
  button.addEventListener('click', () => selectPlatform(button.dataset.platform));
});

document.querySelectorAll('dialog').forEach(dialog => {
  dialog.querySelector('.close').addEventListener('click', () => dialog.close());
  dialog.addEventListener('click', event => {
    if (event.target !== dialog) return;
    const bounds = dialog.getBoundingClientRect();
    if (event.clientX < bounds.left || event.clientX > bounds.right ||
        event.clientY < bounds.top || event.clientY > bounds.bottom) dialog.close();
  });
});
