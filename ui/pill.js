const { invoke } = window.__TAURI__.core;

// The app calls this each time the pill changes.
function show(phase, { settled, guess, notice, button }) {
  const openModels = document.getElementById("open-models");
  openModels.hidden = !button;
  openModels.textContent = button;
  placeButton();
  document.getElementById("pill").className = `pill ${phase}`;
  const line = document.getElementById("words");
  line.parentElement.classList.toggle("notice", Boolean(notice));
  if (notice) {
    line.textContent = notice;
    return;
  }
  // Words keep their element, so a guess fades to white when it settles.
  const spans = line.children;
  let count = 0;
  for (const { 0: word, index } of (settled + guess).matchAll(/\S+\s*/g)) {
    if (!count && !spans.length) line.textContent = "";
    const span = spans[count++] ?? line.appendChild(document.createElement("span"));
    if (span.textContent !== word) span.textContent = word;
    span.className = index + word.trimEnd().length <= settled.length ? "ok" : "";
  }
  if (!count) line.textContent = "";
  while (spans.length > count) spans[count].remove();

  const edge = Math.floor(line.parentElement.getBoundingClientRect().left);
  for (const span of spans) {
    span.style.visibility = span.getBoundingClientRect().left < edge ? "hidden" : "";
  }
}

let placed = "null";
/** Tells the app where the button is, so that only the button takes clicks. */
function placeButton() {
  const box = document.getElementById("open-models").getBoundingClientRect();
  const button = box.width ? {
    x: box.x / innerWidth,
    y: box.y / innerHeight,
    width: box.width / innerWidth,
    height: box.height / innerHeight,
  } : null;
  const place = JSON.stringify(button);
  if (place === placed) return;
  placed = place;
  invoke("set_button", { button });
}

addEventListener("resize", placeButton);
addEventListener("DOMContentLoaded", () => {
  document.getElementById("open-models").addEventListener("click", () => invoke("open_models"));
});
