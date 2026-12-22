//! Cómo se ven los mensajes para que sean iguales a los de T3. Lo que `session-view` no deja elegir
//! está en los parches de `tools/opencode`.

use opencode_ui::readability::TableLook;
use session_view::detail::{Activity, Category, Detail, Placement};

/// Las tablas de T3: rayas finas, sin caja.
pub fn preparar() {
    opencode_ui::readability::set_default_table_look(TableLook::Hairline);
}

/// Con todo lo que dijo cada turno a la vista.
pub fn desplegado() -> Detail {
    let mut d = detalle();
    let suelto = Activity {
        placement: Placement::Separate,
        expanded: false,
    };
    d.set(Category::Commentary, suelto);
    d
}

/// Al terminar un turno, lo que dijo en el medio se pliega con el trabajo.
pub fn detalle() -> Detail {
    let mut d = Detail::default();
    d.set(
        Category::Commentary,
        Activity {
            placement: Placement::Grouped,
            expanded: false,
        },
    );
    d
}
