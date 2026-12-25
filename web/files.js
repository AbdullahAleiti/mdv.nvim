// Runs before first paint: puts the file browser back as it was on the page we came from,
// so it does not blink when switching files. app.js then takes over and refreshes it.
{
  let saved = null;
  try { saved = JSON.parse(sessionStorage.getItem("mdv.files")); } catch {}
  // In full width there is no room beside the text, and the browser would cover it.
  if (document.documentElement.classList.contains("full")) {
    saved = null;
    try { sessionStorage.removeItem("mdv.files"); } catch {}
  }
  if (saved) {
    const files = document.getElementById("files"), list = files.querySelector(".list");
    list.innerHTML = saved.html;
    files.querySelector("b").textContent = saved.title;
    files.style.left = saved.left;
    files.style.width = saved.width;
    const here = location.pathname;
    for (const a of list.querySelectorAll(".item")) {
      const on = a.tagName === "A" && decodeURIComponent(a.pathname) === decodeURIComponent(here);
      a.classList.toggle("here", on);
    }
    for (const c of document.querySelectorAll(".crumb")) c.classList.toggle("on", c.dataset.dir === saved.dir);
    files.hidden = false;
    list.scrollTop = saved.scroll;
  }
}
