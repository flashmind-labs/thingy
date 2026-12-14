//! What the server knows of git hosts: the credentials a user saved, how a token is checked,
//! and the names of repositories and Forgejo servers.

pub mod credential_check;
pub mod credentials;
pub mod model;
