//! El texto final: lo que se dijo, en orden, con el nombre de cada foto en su lugar.

/// Un pedazo de lo que se dijo.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Dicho {
    /// Milisegundos desde que empezó.
    pub desde: u64,
    pub hasta: u64,
    pub texto: String,
    /// Después de qué palabra va cada foto.
    pub fotos: Vec<(usize, u64)>,
}

/// Lo que se va anotando.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Nota {
    pub dichos: Vec<Dicho>,
    /// Las que no quedaron en ninguna frase: cuándo se sacaron.
    pub sueltas: Vec<(u64, u64)>,
}

/// El nombre de la foto que va en este lugar, desde uno.
pub fn nombre(n: usize) -> String {
    format!("mark-{n}")
}

impl Nota {
    /// El texto y las fotos que nombra, en el orden en que aparecen.
    pub fn armar(&self) -> (String, Vec<u64>) {
        enum Va<'a> {
            Dicho(&'a Dicho),
            Foto(u64),
        }
        let dichos = self.dichos.iter().map(|d| (d.desde, Va::Dicho(d)));
        let sueltas = self.sueltas.iter().map(|(en, id)| (*en, Va::Foto(*id)));
        let mut todo: Vec<_> = dichos.chain(sueltas).collect();
        todo.sort_by_key(|(en, _)| *en);

        let mut orden: Vec<u64> = Vec::new();
        let mut nombrar = |id: u64| {
            let n = orden.iter().position(|o| *o == id).unwrap_or_else(|| {
                orden.push(id);
                orden.len() - 1
            });
            format!("[{}]", nombre(n + 1))
        };
        let mut renglones: Vec<String> = Vec::new();
        for (_, va) in todo {
            match va {
                Va::Foto(id) => renglones.push(nombrar(id)),
                Va::Dicho(d) => {
                    let mut palabras: Vec<String> = Vec::new();
                    for (n, p) in d.texto.split_whitespace().enumerate() {
                        let fotos = d.fotos.iter().filter(|(en, _)| *en == n);
                        let nombres: Vec<String> = fotos.map(|(_, id)| nombrar(*id)).collect();
                        palabras.push(match nombres.is_empty() {
                            true => p.to_owned(),
                            false => con_nombre(p, &nombres.join(" ")),
                        });
                    }
                    if !palabras.is_empty() {
                        renglones.push(palabras.join(" "));
                    }
                }
            }
        }
        (renglones.join("\n"), orden)
    }
}

/// `acá,` con su foto es `acá [mark-1],`.
fn con_nombre(palabra: &str, nombre: &str) -> String {
    let fin = palabra.trim_end_matches(|c: char| !c.is_alphanumeric());
    format!("{fin} {nombre}{}", &palabra[fin.len()..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cada_foto_queda_donde_se_la_nombro() {
        let n = Nota {
            dichos: vec![
                Dicho {
                    desde: 9_000,
                    hasta: 12_000,
                    texto: "Y esto alinealo con acá.".into(),
                    fotos: vec![(1, 70), (4, 50)],
                },
                Dicho {
                    desde: 1_000,
                    hasta: 4_000,
                    texto: "Acá, cambiá el texto a Guardar.".into(),
                    fotos: vec![(0, 50)],
                },
            ],
            sueltas: vec![(6_000, 60)],
        };
        let (texto, orden) = n.armar();
        assert_eq!(
            texto,
            "Acá [mark-1], cambiá el texto a Guardar.\n[mark-2]\n\
             Y esto [mark-3] alinealo con acá [mark-1]."
        );
        assert_eq!(orden, [50, 60, 70]);
    }
}
