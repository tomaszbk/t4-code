// Se evalúa en la interfaz oficial: el valor calculado por el navegador de cada token de color, en la
// página y dentro de la barra lateral, y los colores base de Tailwind tal como están escritos.
(() => {
  const nombres = [
    "background", "foreground", "card", "popover", "primary", "primary-foreground", "secondary",
    "muted", "muted-foreground", "message-surface", "accent", "accent-foreground", "error",
    "error-foreground", "error-surface", "border", "input", "info", "info-foreground", "guest",
    "guest-foreground", "success", "success-foreground", "warning", "warning-foreground",
    "warning-surface", "code-background", "secondary-label", "icon-muted",
  ];
  const lateral = [
    "sidebar", "sidebar-foreground", "sidebar-muted-foreground", "sidebar-border",
    "sidebar-row-hover", "sidebar-row-active", "sidebar-row-selected", "secondary-label",
    "sidebar-icon-color", "info-foreground", "success-foreground", "warning-foreground",
    "error-foreground", "guest-foreground",
  ];
  const leer = (padre, lista) => {
    const caja = document.createElement("i");
    padre.append(caja);
    const r = {};
    for (const n of lista) {
      caja.style.color = "";
      caja.style.color = `var(--${n})`;
      r[n] = getComputedStyle(caja).color;
    }
    caja.remove();
    return r;
  };
  const raiz = getComputedStyle(document.documentElement);
  const base = {};
  for (const f of ["zinc", "neutral", "red", "blue", "fuchsia", "emerald", "amber", "indigo", "teal"])
    for (const t of [25, 50, 100, 200, 300, 400, 500, 600, 700, 800, 900, 950]) {
      const v = raiz.getPropertyValue(`--color-${f}-${t}`).trim();
      if (v) base[`${f}-${t}`] = v;
    }
  return {
    base,
    pagina: leer(document.body, nombres),
    lateral: leer(document.querySelector("[data-app-sidebar]"), lateral),
  };
})()
