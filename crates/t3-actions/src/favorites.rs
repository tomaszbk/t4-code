//! Los modelos favoritos: los guarda el servidor en sus ajustes, así que son los mismos en T3 y acá.
//!
//! Portado de T3 Code (MIT): `resolveModelFavoriteSlug` y `modelFavoriteChanges` de
//! `packages/shared/src/serverSettings.ts`.

use serde_json::{Value, json};
use t3_state::record::text;

use crate::config::Config;
use crate::failure::Failure;
use crate::server::Server;

impl Config {
    /// Los que tiene guardados el servidor: `(proveedor, modelo)`, con el nombre del catálogo.
    pub fn favorites(&self) -> Vec<(String, String)> {
        self.saved_favorites()
            .map(|(instance, model)| (instance.into(), self.favorite_slug(instance, model).into()))
            .collect()
    }

    fn saved_favorites(&self) -> impl Iterator<Item = (&str, &str)> {
        let all = self.settings["favorites"].as_array().into_iter().flatten();
        all.filter_map(|one| Some((text(one, "provider")?, text(one, "model")?)))
    }

    /// Versiones viejas guardaban un alias del modelo.
    fn favorite_slug<'a>(&'a self, instance: &str, model: &'a str) -> &'a str {
        let Some(provider) = self.provider(instance) else {
            return model;
        };
        let models = &provider.models;
        if models.iter().any(|m| m.slug == model) {
            return model;
        }
        models
            .iter()
            .find(|m| m.aliases.iter().any(|alias| alias == model))
            .map_or(model, |m| &m.slug)
    }

    /// Lo que hay que mandarle a [`Server::set_favorites`] para poner o sacar uno. Se manda cómo tiene
    /// que quedar, así dos clientes a la vez no se cancelan. Sacarlo nombra también sus alias
    /// guardados: el servidor compara el nombre exacto.
    pub fn favorite_changes(&self, instance: &str, model: &str, favorite: bool) -> Value {
        let mut names = vec![model];
        if !favorite {
            let saved = self.saved_favorites().filter(|(i, m)| {
                *i == instance && *m != model && self.favorite_slug(i, m) == model
            });
            names.extend(saved.map(|(_, m)| m));
        }
        names
            .into_iter()
            .map(|name| json!({ "provider": instance, "model": name, "favorite": favorite }))
            .collect()
    }
}

impl Server {
    /// Cambia un ajuste del servidor, con el nombre que tiene en T3. Repetirlo no hace nada.
    pub fn set_setting(&self, field: &str, value: &Value) -> Result<(), Failure> {
        self.read(
            "server.updateSettings",
            &json!({ "patch": { field: value } }),
        )?;
        Ok(())
    }

    /// El cambio llega por [`ConfigFeed`](crate::ConfigFeed). Repetirlo no hace nada.
    pub fn set_favorites(&self, changes: &Value) -> Result<(), Failure> {
        self.read(
            "server.updateSettings",
            &json!({ "patch": { "setModelFavorites": changes } }),
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::tests::raw;

    #[test]
    fn un_alias_guardado_es_el_mismo_favorito() {
        let mut raw = raw();
        assert!(Config::read(&raw).favorites().is_empty());
        raw["settings"]["favorites"] = json!([
            { "provider": "codex", "model": "n" }, { "provider": "otro", "model": "x" }]);
        let config = Config::read(&raw);
        let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
        assert_eq!(
            config.favorites(),
            [pair("codex", "nuevo"), pair("otro", "x")]
        );
        assert_eq!(
            config.favorite_changes("codex", "nuevo", false),
            json!([{ "provider": "codex", "model": "nuevo", "favorite": false },
                { "provider": "codex", "model": "n", "favorite": false }])
        );
        assert_eq!(
            config.favorite_changes("codex", "nuevo", true),
            json!([{ "provider": "codex", "model": "nuevo", "favorite": true }])
        );
    }
}
