pub mod error;
pub mod peer;
pub mod protocol;
pub mod room;
pub mod router;
pub mod ws_codec;

pub use error::{CollabError, CollabResult};
pub use peer::CollabPeerClient;
pub use protocol::{
    ClaimNodeRequest, JoinRoomRequest, JoinRoomResponse, NodeClaimLock, PeerClientMessage,
    PublishProjectRequest, RoomHostInfo, SetProjectHiddenRequest, TeamEventLogEntry, TeamMember,
    TeamMeta, TeamRoomStatus, TeamSharedProject, TeamSyncEnvelope, TeamSyncEvent,
};
pub use room::CollabHub;
pub use router::collab_routes;
