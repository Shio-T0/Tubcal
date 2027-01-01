const player = document.querySelector('#recording');
const watch = document.querySelector('#watch');
const clipError = document.querySelector('#clip-error');

// Keep native controls available when JavaScript is disabled.
player.controls = false;
watch.hidden = false;

function showError() {
  player.controls = false;
  watch.hidden = clipError.hidden = false;
}

function playShowcase() {
  if (player.error) player.load();
  const focused = document.activeElement === watch;
  watch.hidden = clipError.hidden = true;
  player.controls = true;
  if (focused) player.focus({ preventScroll: true });
  player.play().catch(error => {
    if (error.name !== 'AbortError') showError();
  });
}

watch.addEventListener('click', playShowcase);
document.querySelector('.tour-link').addEventListener('click', event => {
  if (!event.metaKey && !event.ctrlKey && !event.shiftKey) playShowcase();
});
player.addEventListener('error', showError);
