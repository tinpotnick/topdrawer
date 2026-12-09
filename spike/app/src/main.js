const { invoke } = window.__TAURI__.core;

const el = (tag, cls, text) => {
  const n = document.createElement(tag);
  if (cls) n.className = cls;
  if (text !== undefined) n.textContent = text;
  return n;
};

function row(label, value) {
  const r = el("div", "row");
  r.append(el("span", "label", label), el("span", "value", value ?? "—"));
  return r;
}

function card(e) {
  const c = el("div", "card");
  const ok = !e.error && e.magicOk;
  c.append(el("div", ok ? "verdict ok" : "verdict bad",
    e.error ? `Failed: ${e.error}` : ok ? "Top Drawer file, read in full" : "Read, but not a Top Drawer file"));
  c.append(
    row("File name", e.name),
    row("Size", e.size !== undefined ? `${e.size} bytes` : undefined),
    row("SHA-256", e.sha256),
    row("Type (intent)", e.intentType),
    row("Type (provider)", e.resolverType),
    row("Came from", e.from),
    row("Action", e.action),
    row("Arrived", `${e.when}, ${e.how}`),
  );
  return c;
}

async function refresh() {
  const box = document.querySelector("#received");
  try {
    const { items } = await invoke("received");
    box.replaceChildren(...(items.length
      ? [...items].reverse().map(card)
      : [el("p", "hint", "Nothing received yet.")]));
  } catch (err) {
    box.replaceChildren(el("p", "verdict bad", String(err)));
  }
}

async function share() {
  const box = document.querySelector("#sent");
  try {
    const f = await invoke("share_test_file");
    const c = el("div", "card");
    c.append(row("File name", f.name), row("Size", `${f.size} bytes`), row("SHA-256", f.sha256));
    box.prepend(c);
  } catch (err) {
    box.prepend(el("p", "verdict bad", String(err)));
  }
}

window.addEventListener("DOMContentLoaded", () => {
  document.querySelector("#share").addEventListener("click", share);
  document.querySelector("#refresh").addEventListener("click", refresh);
  document.addEventListener("visibilitychange", () => { if (!document.hidden) refresh(); });
  window.addEventListener("focus", refresh);
  refresh();
});
