//! Lo que el usuario hace sobre un servidor de T3 Code: mensajes, cola, adjuntos, hilos, pedidos y
//! equipos vinculados.
//!
//! No puede depender de `rune` ni de crates de OpenCode: la comparten escritorio y celular.
//!
//! - [`Server`] junta las acciones. Todas bloquean: se llaman fuera del hilo de la interfaz.
//! - Las reglas (qué se puede hacer y cuándo) son funciones puras sobre [`Config`] y
//!   [`t3_state::Projection`], para llamarlas al dibujar.

pub mod attachments;
pub mod config;
pub mod devices;
mod failure;
mod favorites;
mod feed;
pub mod files;
pub mod find;
pub mod folder;
pub mod fork;
pub mod limits;
pub mod link;
mod list;
pub mod mentions;
pub mod messages;
pub mod place;
pub mod providers;
pub mod reply;
pub mod requests;
pub mod reveal;
pub mod review;
pub mod rewind;
pub mod selection;
mod server;
pub mod slash;
pub mod snooze;
pub mod terminal;
pub mod threads;
pub mod turn;
pub mod usage;

pub use attachments::{AssetUrl, Attachment, Upload};
pub use config::{Config, ConfigFeed, InteractionMode, Provider, RuntimeMode};
pub use devices::{Access, AccessFeed, Device};
pub use failure::{Failure, Refusal};
pub use feed::Feed;
pub use folder::{Changes, FolderStatus};
pub use fork::ForkPoint;
pub use messages::{Edit, Message, Outgoing};
pub use place::Machine;
pub use reply::Reply;
pub use requests::Requests;
pub use rewind::Rewind;
pub use selection::{OptionValue, Selection};
pub use server::{Pending, Receipt, Server};
pub use threads::{Branch, Folder, NewThread, Project, Workspace};
pub use turn::{Delivery, Queued, SendNow, Turn};
