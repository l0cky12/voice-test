const { invoke } = window.__TAURI__.core;

// The app calls this each time the pill changes.
function show(phase, message, button) {
  document.getElementById("pill").className = `pill ${phase}`;
  document.getElementById("message").textContent = message;
  const openModels = document.getElementById("open-models");
  openModels.hidden = !button;
  openModels.textContent = button;
  placeButton();
  requestAnimationFrame(() => setTimeout(() => invoke("drawn")));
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
// The font can arrive after the button is placed, and then the button moves.
document.fonts.addEventListener("loadingdone", placeButton);
addEventListener("DOMContentLoaded", () => {
  document.getElementById("open-models").addEventListener("click", () => invoke("open_models"));
});
