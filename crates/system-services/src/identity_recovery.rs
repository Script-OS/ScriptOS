//! Identity's read-only creation resolver. The runtime adapter owns raw recovery/claims, current
//! caller authorization and Buffer custody. This core never reads another domain or accepts an
//! orphan object as a replacement for a missing event in the recovered Head history.

use shared::{identity_creation as creation, identity_service as service};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Protocol(service::Error),
    History(creation::Error),
}

/// `head = None` means verified absence in the current recovered domain, never an I/O error.
/// The adapter must bound record acquisition before calling, authorize the direct caller before
/// business lookup, and keep this immutable history pinned until the reply's write is complete.
/// Its acquisition ceiling cannot exceed IDENTITY_MAX_HISTORY_RECORDS; this core also enforces
/// that artifact limit even when the supplied local budget is larger.
/// `output` starts at the already checked request offset within the granted writable window.
pub fn reply_to_recovered_history(
    request: service::Request,
    store_id: [u8; 32],
    head: Option<[u8; 32]>,
    entries: &[creation::HistoryEntry<'_>],
    max_records: u64,
    output: &mut [u8],
) -> Result<service::Reply, Error> {
    if !request.is_canonical() {
        return Err(Error::Protocol(service::Error::Shape));
    }
    let summary = creation::check_history(
        store_id,
        head,
        entries,
        max_records.min(shared::system_boot::IDENTITY_MAX_HISTORY_RECORDS),
    )
    .map_err(Error::History)?;
    let entry = match request.query {
        service::Query::DescribeRecovery => None,
        service::Query::ResolveCreation { event } => {
            let Some(entry) = entries
                .iter()
                .find(|entry| entry.record().raw_object_id() == event)
            else {
                return service::Reply::new(request, service::Status::NotFound, 0)
                    .map_err(Error::Protocol);
            };
            // Reborrow the original canonical records, including membership when present.
            Some(
                creation::HistoryEntry::parse(
                    entry.record().as_bytes(),
                    entry.user().as_bytes(),
                    entry.membership().map(|m| m.as_bytes()),
                )
                .map_err(Error::History)?,
            )
        }
    };
    let observation = service::Observation {
        store_id,
        head,
        sequence: summary.latest.map_or(0, |r| r.sequence),
        created_users: summary.created_users,
        entry,
    };
    if output.len() < request.window_bytes() as usize {
        return Err(Error::Protocol(service::Error::Output));
    }
    let bytes = observation.encode(output).map_err(Error::Protocol)?;
    service::Reply::new(request, service::Status::Success, bytes as u64).map_err(Error::Protocol)
}
