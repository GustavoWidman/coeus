//! the fleet as the dashboard's browser reads it. these shapes are its own:
//! the daemon's wire is positional postcard and job logs are JSON a newer
//! daemon must still read, so neither encoding may bend to suit a browser.
//! [derive] builds them from the domain, which stays the only source of truth.
//!
//! `coeus web` keeps one live copy of the fleet ([fleet]) and of what every
//! machine remembers doing ([history]), and streams it to browsers ([stream])
//! with job logs ([logs]), each read once ([jobs]), written for people
//! ([transcript]) and summed up ([report]). it serves the built web app beside
//! them ([site]), from the real fleet or a simulated one ([fixture]). while
//! the host can serve ([ready]) it connects to the cloudflare tunnel that
//! brings visitors to it ([connector]). what machines tell only when asked is
//! asked while someone watches ([observe]). browsers sign in ([signin]), and
//! order things if the owner lets them ([control], [orders]), on the tailnet
//! alone.

pub mod connector;
pub mod control;
pub mod derive;
pub mod encoding;
pub mod fixture;
pub mod fleet;
pub mod history;
pub mod jobs;
pub mod logs;
pub mod observe;
pub mod orders;
pub mod push;
pub mod ready;
pub mod report;
pub mod session;
pub mod signin;
pub mod site;
pub mod source;
pub mod stream;
pub mod tls;
pub mod transcript;
pub mod view;
pub mod whois;

#[cfg(test)]
mod test;
