//! Making pictures, videos and audio with the services the server has a key for, through
//! flashmind's providers. A video or a 3D model shows the user a card first; the rest do not.

mod crop;
mod grok;
mod input;
mod job;
mod locate;
mod meshy;
mod providers;
mod services;
mod speech;
mod tools;

pub(crate) use crop::{EditPoint, EditPolygon, ExpandPadding};
pub(crate) use grok::GrokPictures;
pub(crate) use input::SentPictures;
pub(crate) use locate::{LOCATE, VisionContext};
pub(crate) use meshy::{Meshy, makes_files, pays, register as register_meshy};
pub(crate) use services::{Making, MediaCatalog, Service, Services, VoiceList};
pub(crate) use speech::AUDIO;
pub(crate) use tools::{
    DirectEditOutcome, DirectImageEdit, EDIT, IMAGE, Media, ModelUsed, VIDEO, register,
    run_direct_edit,
};
