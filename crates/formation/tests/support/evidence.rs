//! Seed existing evidence through the store, independent of the command under test.

use formation_store::contract::{
    ArtifactAuthorRequest, ArtifactId, ArtifactOperationId, ArtifactSource, ArtifactVisibility,
    SaveArtifact,
};
use formation_store::{GroupId, HomeStore, SessionId};
use std::path::Path;

pub(super) fn save(
    home: &Path,
    group: &str,
    seat: &str,
    session: Option<&str>,
    path: &Path,
    revision: Option<u64>,
) -> ArtifactId {
    let session = session.map(|id| SessionId::try_new(id).unwrap());
    let operation = path.file_stem().unwrap().to_str().unwrap();
    HomeStore::open(home)
        .unwrap()
        .save_artifact(&SaveArtifact {
            group_id: &GroupId::try_new(group).unwrap(),
            operation_id: &ArtifactOperationId::try_new(operation).unwrap(),
            source: ArtifactSource::File {
                path,
                file_name: None,
                max_bytes: None,
            },
            attribution: ArtifactAuthorRequest::VerifiedSeat {
                seat_id: seat,
                occupant_generation: 1,
                session_id: session.as_ref(),
            },
            visibility: ArtifactVisibility::Handoff,
            task_ref: None,
            group_revision: revision,
            at: 1,
        })
        .unwrap()
        .record()
        .artifact_id
        .clone()
}
