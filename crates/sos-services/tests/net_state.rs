#[path = "../src/net_state.rs"]
mod net_state;

#[test]
fn net_state_clears_reused_words_before_storing_go_dma_hpa() {
    let dma_hpa = 0x1_2345_6000u64;
    let mut words = [u32::MAX; 8];
    let mut writes = Vec::new();
    net_state::initialize_state(dma_hpa, |word, value| {
        writes.push((word, value));
        words[word] = value;
    });

    assert_eq!(writes.len(), 10);
    assert_eq!(
        &writes[..8],
        &[
            (0, 0),
            (1, 0),
            (2, 0),
            (3, 0),
            (4, 0),
            (5, 0),
            (6, 0),
            (7, 0),
        ]
    );
    assert_eq!(writes[8..], [(3, 0x2345_6000), (4, 1)]);
    assert_eq!(words, [0, 0, 0, 0x2345_6000, 1, 0, 0, 0]);
}

#[test]
fn net_dma_hpa_must_be_page_aligned_and_fit_legacy_queue_pfn() {
    use net::virtio::DESC_RX_OFF;

    assert!(net_state::valid_dma_hpa(0x8A00_0000));
    assert!(!net_state::valid_dma_hpa(0));
    assert!(!net_state::valid_dma_hpa(0x8A00_0001));

    let max_hpa = (u32::MAX as usize) * 4096 - DESC_RX_OFF;
    assert!(net_state::valid_dma_hpa(max_hpa));
    assert!(!net_state::valid_dma_hpa(max_hpa + 4096));
    assert!(!net_state::valid_dma_hpa(usize::MAX & !0xFFF));
}
