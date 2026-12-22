// Se ejecuta en la página oficial antes de la foto: cierra los paneles y tapa el nombre del equipo.
(async () => {
  const esperar = (ms) => new Promise((r) => setTimeout(r, ms));
  const boton = (n) =>
    [...document.querySelectorAll("button")].find((b) => (b.getAttribute("aria-label") ?? "").match(n));
  for (const n of [/right panel/i, /terminal drawer/i, /details/i]) {
    const b = boton(n);
    if (b?.getAttribute("aria-pressed") === "true" || b?.getAttribute("aria-expanded") === "true") {
      b.click();
      await esperar(500);
    }
  }
  const textos = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
  while (textos.nextNode())
    if (/MacBook/.test(textos.currentNode.data)) textos.currentNode.data = "Laptop";
  return [...document.querySelectorAll("button")]
    .filter((b) => b.getBoundingClientRect().top < 52)
    .map((b) => `${b.getAttribute("aria-label")}|${b.getAttribute("aria-pressed")}`)
    .join(", ");
})();
