"use strict";

// The visitor's own connection.
const net = document.getElementById("net");
const showConnection = () => {
  net.classList.toggle("off", !navigator.onLine);
  net.lastElementChild.textContent = navigator.onLine ? "You are online. The app does not care." : "You are offline. The app still works.";
  net.hidden = false;
};
showConnection();
addEventListener("online", showConnection);
addEventListener("offline", showConnection);

// The film starts with sound, and then shows its own controls.
const film = document.querySelector("#film video");
if (film) {
  const watch = document.createElement("button");
  watch.type = "button";
  watch.className = "watch";
  watch.textContent = "Watch the film";
  film.controls = false;
  film.addEventListener("play", () => { film.controls = true; watch.remove(); }, { once: true });
  watch.addEventListener("click", () => { film.play(); film.focus(); });
  film.after(watch);
}

// Copy buttons
for (const snippet of document.querySelectorAll("pre[aria-label]")) {
  const code = snippet.querySelector("code");
  const button = document.createElement("button");
  button.type = "button";
  button.className = "copy";
  button.textContent = "Copy";
  button.setAttribute("aria-label", `Copy: ${snippet.getAttribute("aria-label")}`);
  const status = document.createElement("span");
  status.className = "copied";
  status.setAttribute("role", "status");
  button.addEventListener("click", async () => {
    try {
      await navigator.clipboard.writeText(code.textContent);
      status.textContent = "Copied";
    } catch {
      status.textContent = "Select the text and copy it yourself";
    }
    setTimeout(() => (status.textContent = ""), 2500);
  });
  const box = document.createElement("div");
  box.className = "snippet";
  snippet.before(box);
  snippet.tabIndex = 0;
  snippet.setAttribute("role", "region");
  box.append(snippet, status, button);
}

// Clips play while they are in view, and stay stopped once a person stops them.
const calm = matchMedia("(prefers-reduced-motion: reduce)").matches;
const seen = new IntersectionObserver((entries) => {
  for (const { target, isIntersecting } of entries) {
    if (isIntersecting && !target.dataset.stopped) target.play().catch(() => {});
    else target.pause();
  }
}, { threshold: 0.35 });
for (const clip of calm ? [] : document.querySelectorAll("[data-clip]")) {
  clip.controls = false;
  const button = document.createElement("button");
  button.type = "button";
  button.className = "stop";
  const label = () => (button.textContent = clip.paused ? "Play" : "Pause");
  label();
  button.setAttribute("aria-label", `Play or pause: ${clip.getAttribute("aria-label")}`);
  button.addEventListener("click", () => {
    if (clip.paused) { delete clip.dataset.stopped; clip.play(); } else { clip.dataset.stopped = "1"; clip.pause(); }
  });
  clip.addEventListener("play", label);
  clip.addEventListener("pause", label);
  clip.after(button);
  seen.observe(clip);
}

// The page rail marks the chapter in view, like the one in the app.
const rail = [...document.querySelectorAll(".rail a")];
const chapters = new IntersectionObserver((entries) => {
  for (const { target, isIntersecting } of entries) {
    if (!isIntersecting) continue;
    for (const link of rail) {
      if (link.hash === `#${target.id}`) link.setAttribute("aria-current", "true");
      else link.removeAttribute("aria-current");
    }
  }
}, { rootMargin: "-45% 0px -50% 0px" });
for (const chapter of document.querySelectorAll(".ch")) chapters.observe(chapter);
