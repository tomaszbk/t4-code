// Junta capturas y lee píxeles, sin dependencias.
//
//   node pares.mjs juntar A.png B.png salida.png [--recorte x,y,ancho,alto] [--zoom N] [--abajo]
//   node pares.mjs punto A.png x,y [x,y…]          el color de cada punto
//
// Las coordenadas son píxeles de la imagen.
import { readFileSync, writeFileSync } from "node:fs";
import { crc32, deflateSync, inflateSync } from "node:zlib";

function leer(ruta) {
  const b = readFileSync(ruta);
  const partes = [];
  let [w, h, canales] = [0, 0, 4];
  for (let i = 8; i < b.length; ) {
    const largo = b.readUInt32BE(i);
    const tipo = b.toString("latin1", i + 4, i + 8);
    const datos = b.subarray(i + 8, i + 8 + largo);
    if (tipo === "IHDR") {
      [w, h] = [datos.readUInt32BE(0), datos.readUInt32BE(4)];
      if (datos[8] !== 8 || datos[12]) throw new Error("solo PNG de 8 bits sin entrelazar");
      canales = { 2: 3, 6: 4 }[datos[9]];
    }
    if (tipo === "IDAT") partes.push(datos);
    i += largo + 12;
  }
  const crudo = inflateSync(Buffer.concat(partes));
  const paso = w * canales;
  const lineas = Buffer.alloc(paso * h);
  for (let y = 0; y < h; y++) {
    const filtro = crudo[y * (paso + 1)];
    for (let x = 0; x < paso; x++) {
      const v = crudo[y * (paso + 1) + 1 + x];
      const a = x >= canales ? lineas[y * paso + x - canales] : 0;
      const c = y ? lineas[(y - 1) * paso + x] : 0;
      const d = y && x >= canales ? lineas[(y - 1) * paso + x - canales] : 0;
      let p = 0;
      if (filtro === 1) p = a;
      else if (filtro === 2) p = c;
      else if (filtro === 3) p = (a + c) >> 1;
      else if (filtro === 4) {
        const [pa, pb, pc] = [Math.abs(c - d), Math.abs(a - d), Math.abs(a + c - 2 * d)];
        p = pa <= pb && pa <= pc ? a : pb <= pc ? c : d;
      }
      lineas[y * paso + x] = v + p;
    }
  }
  return { w, h, punto: (x, y) => [0, 1, 2].map((k) => lineas[y * paso + x * canales + k]) };
}

function escribir(ruta, w, h, punto) {
  const crudo = Buffer.alloc((w * 3 + 1) * h);
  for (let y = 0; y < h; y++)
    for (let x = 0; x < w; x++) crudo.set(punto(x, y), y * (w * 3 + 1) + 1 + x * 3);
  const trozo = (tipo, datos) => {
    const cuerpo = Buffer.concat([Buffer.from(tipo, "latin1"), datos]);
    const t = Buffer.alloc(cuerpo.length + 8);
    t.writeUInt32BE(datos.length, 0);
    cuerpo.copy(t, 4);
    t.writeUInt32BE(crc32(cuerpo), cuerpo.length + 4);
    return t;
  };
  const cabeza = Buffer.alloc(13);
  cabeza.writeUInt32BE(w, 0);
  cabeza.writeUInt32BE(h, 4);
  cabeza.set([8, 2, 0, 0, 0], 8);
  writeFileSync(
    ruta,
    Buffer.concat([
      Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]),
      trozo("IHDR", cabeza),
      trozo("IDAT", deflateSync(crudo, { level: 9 })),
      trozo("IEND", Buffer.alloc(0)),
    ]),
  );
}

const [orden, ...resto] = process.argv.slice(2);
const opcion = (n) => {
  const i = resto.indexOf(n);
  return i < 0 ? undefined : resto[i + 1];
};
if (orden === "punto") {
  const im = leer(resto[0]);
  for (const p of resto.slice(1)) {
    const c = im.punto(...p.split(",").map(Number));
    console.log(p, "#" + c.map((v) => v.toString(16).padStart(2, "0")).join(""));
  }
} else if (orden === "juntar") {
  const [a, b] = [leer(resto[0]), leer(resto[1])];
  const [x0, y0, w, h] = (opcion("--recorte") ?? `0,0,${a.w},${a.h}`).split(",").map(Number);
  const z = Number(opcion("--zoom") ?? 1);
  const abajo = resto.includes("--abajo");
  const [W, H, sep] = [Math.round(w * z), Math.round(h * z), 8];
  // Al achicar promedia, para que el texto siga leyéndose.
  const muestra = (im, x, y) => {
    const [n, suma] = [Math.max(1, Math.round(1 / z)), [0, 0, 0]];
    for (let i = 0; i < n * n; i++) {
      const [px, py] = [Math.floor(x / z) + (i % n), Math.floor(y / z) + Math.floor(i / n)];
      im.punto(Math.min(x0 + px, im.w - 1), Math.min(y0 + py, im.h - 1)).forEach((v, k) => (suma[k] += v));
    }
    return suma.map((v) => Math.round(v / (n * n)));
  };
  escribir(resto[2], abajo ? W : 2 * W + sep, abajo ? 2 * H + sep : H, (x, y) => {
    const v = abajo ? y : x;
    const corte = abajo ? H : W;
    if (v >= corte && v < corte + sep) return [255, 0, 128];
    const segunda = v >= corte + sep;
    return muestra(segunda ? b : a, abajo || !segunda ? x : x - W - sep, abajo && segunda ? y - H - sep : y);
  });
} else {
  throw new Error("uso: pares.mjs juntar|punto …");
}
