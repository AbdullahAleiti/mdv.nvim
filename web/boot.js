// Runs before first paint so the page never flashes the wrong theme.
{
  let t = null;
  try { t = localStorage.getItem("mdv.theme"); } catch {}
  t ||= document.documentElement.dataset.defaultTheme;
  if (t !== "light" && t !== "dark") t = matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light";
  document.documentElement.dataset.theme = t;
  let open = null;
  try { open = localStorage.getItem("mdv.panel"); } catch {}
  if (open === "1") document.documentElement.classList.add("panel-open");
}
