//! La lista de hilos de la barra lateral.
//!
//! - [`record`], [`state`]: lo que se guarda de cada servidor y cómo se mantiene al día.
//! - [`rules`], [`family`], [`inbox`], [`sort`], [`settled`]: las reglas de T3, una por tema.
//! - [`alert`]: de cada hilo, lo que hace falta para decidir si avisar.
//! - [`act`]: qué se puede hacer con cada hilo, y hasta dónde se lo vio.
//! - [`list`]: junta todo y arma [`crate::sidebar::Sidebar`].
//!
//! Nada de acá usa la red ni mira el reloj. Eso lo hace [`crate::shells`].

pub mod act;
pub mod alert;
pub mod family;
pub mod inbox;
pub mod list;
pub mod record;
pub mod rules;
pub mod settled;
pub mod sort;
pub mod state;
pub mod time;
