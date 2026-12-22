// The app calls this each time the pill changes.
function show(phase, words) {
  document.getElementById("pill").className = `pill ${phase}`;
  document.getElementById("words").textContent = words;
}
