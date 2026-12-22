//! Compara el estado local con el del servidor, campo por campo y sin excepciones.

use serde_json::Value;
use t3_state::Projection;

/// Las diferencias, con su ruta. Vacío si son iguales, incluido el orden de las listas.
pub fn compare(server: &Value, local: &Value) -> Vec<String> {
    let mut out = Vec::new();
    walk("", server, local, &mut out);
    out
}

pub fn as_value(projection: &Projection) -> Value {
    serde_json::to_value(projection).expect("una proyección siempre se puede escribir")
}

fn short(value: &Value) -> String {
    let text = value.to_string();
    let mut cut: String = text.chars().take(120).collect();
    if cut.len() < text.len() {
        cut.push('…');
    }
    cut
}

/// El id de un registro; las filas visibles llevan el del ítem.
fn key(value: &Value) -> Option<&str> {
    value["id"].as_str().or(value["sourceItemId"].as_str())
}

fn walk(path: &str, server: &Value, local: &Value, out: &mut Vec<String>) {
    match (server, local) {
        (Value::Object(a), Value::Object(b)) => {
            for (name, value) in a {
                match b.get(name) {
                    Some(other) => walk(&format!("{path}.{name}"), value, other, out),
                    None => out.push(format!("{path}.{name}: falta acá ({})", short(value))),
                }
            }
            for (name, value) in b {
                if !a.contains_key(name) {
                    out.push(format!("{path}.{name}: sobra acá ({})", short(value)));
                }
            }
        }
        (Value::Array(a), Value::Array(b)) => {
            let keys = |list: &[Value]| list.iter().map(|v| key(v).map(str::to_string)).collect();
            let (ka, kb): (Vec<Option<String>>, Vec<Option<String>>) = (keys(a), keys(b));
            if ka == kb {
                for (i, (x, y)) in a.iter().zip(b).enumerate() {
                    let name = key(x).map_or(i.to_string(), str::to_string);
                    walk(&format!("{path}[{name}]"), x, y, out);
                }
                return;
            }
            for (i, k) in ka.iter().enumerate() {
                match kb.iter().position(|other| other == k) {
                    Some(j) => {
                        let name = k.clone().unwrap_or(i.to_string());
                        walk(&format!("{path}[{name}]"), &a[i], &b[j], out);
                    }
                    None => out.push(format!("{path}: falta {}", short(&a[i]))),
                }
            }
            for (j, k) in kb.iter().enumerate() {
                if !ka.contains(k) {
                    out.push(format!("{path}: sobra {}", short(&b[j])));
                }
            }
            let (mut sa, mut sb) = (ka.clone(), kb.clone());
            sa.sort();
            sb.sort();
            if sa == sb {
                let at = ka.iter().zip(&kb).position(|(x, y)| x != y).unwrap_or(0);
                out.push(format!(
                    "{path}: mismo contenido en otro orden desde la posición {at}"
                ));
            }
        }
        (a, b) if a == b => {}
        (a, b) => out.push(format!("{path}: servidor {} · acá {}", short(a), short(b))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn dice_donde() {
        let a = json!({ "x": [{ "id": "1", "v": 1 }, { "id": "2" }], "y": null });
        assert!(compare(&a, &a).is_empty());
        let b = json!({ "x": [{ "id": "2" }, { "id": "1", "v": 2 }] });
        let found = compare(&a, &b);
        assert_eq!(found.len(), 3, "{found:?}");
        assert!(found[0].starts_with(".x[1].v: servidor 1"));
        assert!(found[1].contains("otro orden"));
        assert!(found[2].starts_with(".y: falta"));
    }
}
