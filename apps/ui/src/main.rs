mod api;
mod app;
mod backups;
mod browser;
mod compute_settings;
mod settings;
use leptos::prelude::*;

fn main() {
    console_error_panic_hook::set_once();
    leptos::mount::mount_to_body(|| view! {<app::App/>});
}
