//! En qué momento se dijo cada «acá». El servidor de voz devuelve solo el texto, así que se busca:
//! se le pasa el principio del audio, cada vez más ajustado, hasta dar con dónde aparece la palabra.

/// Las que señalan algo, sin tildes. «Está» no es «esta»: el modelo las escribe distinto.
const SENAS: [&str; 13] = [
    "aca", "aqui", "ahi", "alli", "alla", "esto", "este", "esta", "estos", "estas", "here", "this",
    "these",
];

/// Con qué precisión alcanza, en muestras a 16 kHz: 0,2 segundos.
const FINO: usize = 3_200;

/// Cuál de las que señalan es.
fn sena(palabra: &str) -> Option<&'static str> {
    let limpia = palabra.trim_matches(|c: char| !c.is_alphanumeric());
    let limpia = limpia.to_lowercase();
    if ["está", "estás"].contains(&&*limpia) {
        return None;
    }
    let limpia = limpia.replace('á', "a").replace('í', "i");
    SENAS.into_iter().find(|s| **s == limpia)
}

/// Las posiciones de las palabras que señalan.
pub fn senas_en(texto: &str) -> Vec<usize> {
    let palabras = texto.split_whitespace().enumerate();
    palabras
        .filter(|(_, p)| sena(p).is_some())
        .map(|(n, _)| n)
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ubicada {
    /// Cuál palabra del texto, desde cero.
    pub palabra: usize,
    /// En qué muestra del audio termina de decirse.
    pub en: usize,
}

/// Cuándo se dijo cada una. `oir` pasa a texto un pedazo; si no puede, esa queda sin ubicar.
pub fn ubicar(
    texto: &str,
    pcm: &[i16],
    mut oir: impl FnMut(&[i16]) -> Option<String>,
) -> Vec<Ubicada> {
    // Cuántas veces dice la misma: un «está» cortado al medio parece «esta», y no es un «acá».
    let veces = |texto: &str, cual| {
        let palabras = texto.split_whitespace().filter_map(sena);
        palabras.filter(|s| *s == cual).count()
    };
    let palabras: Vec<&str> = texto.split_whitespace().collect();
    let mut desde = 0;
    let mut salen = Vec::new();
    for palabra in senas_en(texto) {
        let Some(cual) = sena(palabras[palabra]) else {
            continue;
        };
        let van = veces(&palabras[..palabra].join(" "), cual);
        // En `menos` todavía no se dijo; en `mas` ya sí.
        let (mut menos, mut mas) = (desde, pcm.len());
        while mas - menos > FINO {
            let medio = usize::midpoint(menos, mas);
            let Some(va) = oir(&pcm[..medio]) else {
                return salen;
            };
            match veces(&va, cual) > van {
                true => mas = medio,
                false => menos = medio,
            }
        }
        desde = menos;
        salen.push(Ubicada { palabra, en: mas });
    }
    salen
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Una voz inventada que dice una palabra por segundo.
    fn habla(texto: &str) -> (Vec<i16>, impl Fn(&[i16]) -> Option<String>) {
        let palabras: Vec<String> = texto.split_whitespace().map(str::to_owned).collect();
        let pcm = vec![0; palabras.len() * 16_000];
        let oir = move |p: &[i16]| Some(palabras[..p.len() / 16_000].join(" "));
        (pcm, oir)
    }

    #[test]
    fn encuentra_cuando_se_dijo_cada_una() {
        let texto = "bueno, acá cambiá el texto. Y acá, alineá esto";
        let (pcm, oir) = habla(texto);
        let mut veces = 0;
        let salen = ubicar(texto, &pcm, |p| {
            veces += 1;
            oir(p)
        });
        let segundos: Vec<_> = salen
            .iter()
            .map(|u| (u.palabra, u.en.div_ceil(1_600)))
            .collect();
        assert_eq!(segundos.len(), 3);
        for ((palabra, decimas), dicha) in segundos.iter().zip([1, 6, 8]) {
            assert_eq!(*palabra, dicha);
            let termina = (dicha + 1) * 10;
            assert!(
                (termina..=termina + 2).contains(decimas),
                "{palabra}: {decimas}"
            );
        }
        assert!(veces <= 20, "{veces}");
    }

    #[test]
    fn un_esta_cortado_no_es_un_aca() {
        // Hasta que se termina de decir, «está» suena a «esta».
        let oir = |p: &[i16]| {
            let dichas = ["esta", "está", "está mal", "está mal acá"];
            Some(dichas[(p.len() / 16_000).min(3)].to_owned())
        };
        let salen = ubicar("está mal acá", &[0; 64_000], oir);
        assert_eq!(salen.len(), 1);
        assert!((48_000..=48_000 + FINO).contains(&salen[0].en));
    }

    #[test]
    fn sin_senas_no_pregunta_nada() {
        assert!(ubicar("está medido, ahora anda", &[0; 99], |_| panic!()).is_empty());
        assert_eq!(senas_en("Está acá. ¿Este? here!"), [1, 2, 3]);
        assert_eq!(senas_en("Esta caja está bien, estas no"), [0, 4]);
    }
}
