use net::virtio::{DESC_RX_OFF, DMA_MIN_SIZE};

/// 清空复用状态块后保存 DMA HPA，word offset 按 u32 计。
pub fn initialize_state(dma_hpa: u64, mut write_word: impl FnMut(usize, u32)) {
    for word in 0..8 {
        write_word(word, 0);
    }
    write_word(3, dma_hpa as u32);
    write_word(4, (dma_hpa >> 32) as u32);
}

/// 验证地址可表示 legacy RX QueuePFN，且完整 DMA 区间加法不溢出。
pub fn valid_dma_hpa(dma_hpa: usize) -> bool {
    if dma_hpa == 0 || dma_hpa & 0xFFF != 0 || dma_hpa.checked_add(DMA_MIN_SIZE - 1).is_none() {
        return false;
    }
    dma_hpa
        .checked_add(DESC_RX_OFF)
        .and_then(|rx_desc_hpa| u32::try_from(rx_desc_hpa >> 12).ok())
        .is_some()
}
