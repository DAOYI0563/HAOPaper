mod actions;
mod api;
mod app;
mod backups;
mod branch_tools;
mod browser;
mod chat_sources;
mod compute_settings;
mod evidence;
mod experiments;
mod paper_hub;
mod policy_eval;
mod reader;
mod recovery_preflight;
mod settings;
mod workflow;
use leptos::prelude::*;

fn main() {
    console_error_panic_hook::set_once();
    leptos::mount::mount_to_body(|| view! {<app::App/>});
}
