// Sticky nav shadow
const nav = document.getElementById("nav");
const onScroll = () => nav.classList.toggle("scrolled", window.scrollY > 8);
window.addEventListener("scroll", onScroll, { passive: true });
onScroll();

// Platform detection for the hero download button
const isWin = /Win/i.test(navigator.platform || navigator.userAgent);
if (isWin) {
  document.getElementById("dl-label").textContent = "Download for Windows";
  document.getElementById("dl-other").textContent = "Also on macOS";
}

// Reveal on scroll
const io = new IntersectionObserver((entries) => {
  for (const e of entries) {
    if (e.isIntersecting) { e.target.classList.add("in"); io.unobserve(e.target); }
  }
}, { threshold: 0.12, rootMargin: "0px 0px -40px 0px" });
document.querySelectorAll(".reveal").forEach((el) => io.observe(el));

// Before / after slider
const compare = document.getElementById("compare");
compare.querySelector("input").addEventListener("input", (e) => {
  compare.style.setProperty("--pos", e.target.value + "%");
});

// Shortcuts table: defaults from crates/snapr-core/src/actions.rs
const SHORTCUTS = [
  ["Capture an area",             "⌘ ⇧ 4",   "Alt Shift 2"],
  ["Capture the full screen",     "⌘ ⇧ 3",   "Alt Shift 1"],
  ["All-in-one",                  "⌘ ⇧ 5",   "Alt Shift 0"],
  ["Capture the same area again", "⌥ ⌘ ⇧ 4", "Alt Shift 4"],
  ["Capture a window",            "⌥ ⇧ 3",   "Alt Shift 3"],
  ["Record a video",              "⌥ ⇧ 5",   "Alt Shift 5"],
  ["Record a GIF",                "⌥ ⇧ 6",   "Alt Shift 6"],
  ["Copy text from the screen",   "⌥ ⇧ 7",   "Alt Shift 7"],
  ["Scrolling capture",           "⌥ ⇧ 8",   "Alt Shift 8"],
  ["Self-timer",                  "⌥ ⇧ 9",   "Alt Shift 9"],
  ["Open history",                "⌥ ⇧ H",   "Alt Shift H"],
  ["Pin the last capture",        "⌥ ⇧ P",   "Alt Shift P"],
];
const keysEl = document.getElementById("keys");
const note = document.getElementById("keys-note");
const noteMac = note.textContent;
const noteWin = "Change any shortcut in Snapr’s Settings › Shortcuts.";

function renderKeys(os) {
  keysEl.innerHTML = "";
  for (const [label, mac, win] of SHORTCUTS) {
    const row = document.createElement("div");
    row.className = "key-row";
    const name = document.createElement("span");
    name.textContent = label;
    const combo = document.createElement("div");
    combo.className = "combo";
    for (const k of (os === "mac" ? mac : win).split(" ")) {
      const kbd = document.createElement("kbd");
      kbd.textContent = k;
      combo.appendChild(kbd);
    }
    row.append(name, combo);
    keysEl.appendChild(row);
  }
  note.textContent = os === "mac" ? noteMac : noteWin;
  document.querySelectorAll(".seg button").forEach((b) =>
    b.setAttribute("aria-selected", String(b.dataset.os === os)));
}
document.querySelectorAll(".seg button").forEach((b) =>
  b.addEventListener("click", () => renderKeys(b.dataset.os)));
renderKeys(isWin ? "win" : "mac");
