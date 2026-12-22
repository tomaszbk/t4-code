// Se evalúa en la app oficial: caja, letra y colores ya calculados de lo que se ve.
(() => {
  const lienzo = document.createElement("canvas").getContext("2d", { willReadFrequently: true });
  lienzo.canvas.width = lienzo.canvas.height = 1;
  const color = (c) => {
    lienzo.clearRect(0, 0, 1, 1);
    lienzo.fillStyle = c;
    lienzo.fillRect(0, 0, 1, 1);
    const d = lienzo.getImageData(0, 0, 1, 1).data;
    return "#" + [...d].map((x) => x.toString(16).padStart(2, "0")).join("");
  };
  const out = [];
  for (const e of document.querySelectorAll("body *")) {
    const r = e.getBoundingClientRect();
    if (!r.width || !r.height || r.bottom < 0 || r.top > innerHeight) continue;
    const s = getComputedStyle(e);
    if (s.visibility === "hidden" || s.opacity === "0") continue;
    const texto = [...e.childNodes].filter((n) => n.nodeType === 3).map((n) => n.data.trim()).join(" ").trim();
    const fondo = s.backgroundColor !== "rgba(0, 0, 0, 0)" ? color(s.backgroundColor) : "";
    const borde = ["Top", "Right", "Bottom", "Left"].map((l) => (parseFloat(s[`border${l}Width`]) && s[`border${l}Style`] !== "none" ? `${l[0]}${s[`border${l}Width`]}${color(s[`border${l}Color`])}` : "")).join("");
    const svg = e.tagName === "svg";
    if (!texto && !fondo && !borde && !svg && s.boxShadow === "none") continue;
    out.push(
      `${r.x.toFixed(1)},${r.y.toFixed(1)} ${r.width.toFixed(1)}x${r.height.toFixed(1)}` +
        (fondo && ` bg${fondo}`) + (borde && ` bd:${borde}`) +
        (parseFloat(s.borderRadius) ? ` r${s.borderRadius}` : "") +
        (s.boxShadow !== "none" ? ` sh[${s.boxShadow.slice(0, 160)}]` : "") +
        (s.opacity !== "1" ? ` op${s.opacity}` : "") +
        (svg ? ` svg.${e.getAttribute("class")?.slice(0, 40)} ${color(s.color)}` : "") +
        (texto ? ` «${texto.slice(0, 50)}» ${s.fontSize}/${s.lineHeight} w${s.fontWeight} ls${s.letterSpacing} ${color(s.color)} ${s.fontFamily.slice(0, 28)}` : ""),
    );
  }
  return out;
})()
