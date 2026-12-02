// Mockup pages: the scheme from ?light, and the client's own icon paths (crates/wsx-web/web/lib.js ICONS).
if (location.search.includes("light")) document.documentElement.dataset.scheme = "light";
const ICONS = {
  back: "M12.5 4.5 7 10l5.5 5.5",
  chevron: "M7.5 4.5 13 10l-5.5 5.5",
  attach: "M14.5 9.5 9 15a3 3 0 0 1-4.2-4.2l6-6a2 2 0 0 1 2.8 2.8l-5.7 5.7a1 1 0 0 1-1.4-1.4L11 7.4",
  down: "M10 4v12M5 11l5 5 5-5",
  send: "M10 16V4M5 9l5-5 5 5",
  fail: "M5.5 5.5l9 9M14.5 5.5l-9 9",
  play: "M7 4.5v11l8.5-5.5z",
  unchecked: "M10 3 18 17H2ZM10 8.5v3.5M10 14.5h.01",
  routines: "M10 4.5a5.5 5.5 0 1 0 0 11 5.5 5.5 0 0 0 0-11ZM10 7v3.2l2 1.3",
  overview: "M5 3.5h7l3 3v10H5zM12 3.5v3h3M7.5 10h5M7.5 13h5",
  more: "M5 10h.01M10 10h.01M15 10h.01",
};
for (const node of document.querySelectorAll("i[data-icon]")) {
  const svg = `<svg class="icon ${node.className}" viewBox="0 0 20 20" aria-hidden="true"${node.dataset.icon === "more" ? ' style="stroke-width:2.5"' : ""}><path d="${ICONS[node.dataset.icon]}"/></svg>`;
  node.outerHTML = svg;
}
