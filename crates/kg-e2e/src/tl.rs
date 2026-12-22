//! Згенероване з `tl/secret_api.tl` (`build.rs`). Назовні не виходить: решта коду бачить типи з
//! [`crate::chat`].

/// Конструктори, кожен — своя структура.
#[allow(dead_code, clippy::all, clippy::pedantic, clippy::restriction)]
pub(crate) mod types {
    include!(concat!(env!("OUT_DIR"), "/types.rs"));
}

/// Типи, кожен — перелік своїх конструкторів.
#[allow(dead_code, clippy::all, clippy::pedantic, clippy::restriction)]
pub(crate) mod enums {
    include!(concat!(env!("OUT_DIR"), "/enums.rs"));
}
