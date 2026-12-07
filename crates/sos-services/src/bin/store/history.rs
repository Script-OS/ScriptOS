use lore_store::{Error, Repo, StoreBackend};

#[derive(Debug)]
pub(super) enum HistoryError {
    Store(Error),
    NoSpace,
}

/// Publish the count only after successfully verifying and encoding the last row.
pub(super) fn encode<B: StoreBackend>(
    repo: &Repo<B>,
    branch: &str,
    out: &mut [u8],
) -> Result<usize, HistoryError> {
    let (header, data) = out.split_at_mut_checked(4).ok_or(HistoryError::NoSpace)?;
    header.fill(0);
    let mut rows = data.chunks_exact_mut(40);
    let capacity = rows.len();
    let mut count = 0u32;
    for entry in repo.history_iter(branch).map_err(HistoryError::Store)? {
        let commit = entry.map_err(HistoryError::Store)?;
        if commit.seq > capacity as u64 {
            return Err(HistoryError::NoSpace);
        }
        let row = rows.next().ok_or(HistoryError::NoSpace)?;
        row[..8].copy_from_slice(&commit.seq.to_le_bytes());
        row[8..].copy_from_slice(commit.address().as_bytes());
        count += 1;
    }
    header.copy_from_slice(&count.to_le_bytes());
    Ok(count as usize)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lore_store::MemBackend;

    #[test]
    fn exact_fit_keeps_newest_first_and_never_touches_the_next_byte() {
        let mut repo = Repo::new(MemBackend::new());
        let first = repo.commit(b"first").unwrap().commit.address();
        let second = repo.commit(b"second").unwrap().commit.address();
        let mut page = [0xaa; 85];
        assert_eq!(encode(&repo, "main", &mut page[..84]).unwrap(), 2);
        assert_eq!(page[..4], 2u32.to_le_bytes());
        assert_eq!(page[4..12], 2u64.to_le_bytes());
        assert_eq!(&page[12..44], second.as_bytes());
        assert_eq!(page[44..52], 1u64.to_le_bytes());
        assert_eq!(&page[52..84], first.as_bytes());
        assert_eq!(page[84], 0xaa);
    }

    #[test]
    fn oversized_history_stops_at_the_tip_and_publishes_no_rows() {
        let mut repo = Repo::new(MemBackend::new());
        let mut page = [0xaa; 84];
        assert_eq!(encode(&repo, "main", &mut page[..4]).unwrap(), 0);
        for _ in 0..8 {
            repo.commit(b"same").unwrap();
        }
        let before = repo.stats().gets;
        assert!(matches!(encode(&repo, "main", &mut page[..83]), Err(HistoryError::NoSpace)));
        assert_eq!(repo.stats().gets - before, 1);
        assert_eq!(page[..4], [0; 4]);
        assert!(page[4..].iter().all(|&byte| byte == 0xaa));
        assert!(matches!(encode(&repo, "absent", &mut page), Err(HistoryError::Store(Error::BranchNotFound { .. }))));
    }
}
