//! Making pictures, videos and audio with the services the server has a key for, through
//! flashmind's providers. A video shows the user a card first; the rest do not.

mod input;
mod job;
mod services;
mod speech;
mod tools;

#[cfg(test)]
#[path = "../../tests/tools_media.rs"]
mod tests;

pub(crate) use input::SentPictures;
pub(crate) use services::{Service, Services, VoiceList};
pub(crate) use speech::AUDIO;
pub(crate) use tools::{IMAGE, Media, VIDEO, register};
