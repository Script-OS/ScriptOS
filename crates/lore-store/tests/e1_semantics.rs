//! E2a 语义验证（Tier 2，host，真实公共入口）：
//!
//! 1. `content_addressing_deduplicates_objects`——内容寻址去重：
//!    同内容二次提交 → 内容对象（块 + manifest）零新增，仅链新增 1 个提交对象（stats 证据）；
//! 2. `revision_chain_traverses_to_root`——修订链：连续提交沿父指针遍历至根；
//! 3. `branches_commit_independently`——分支：A/B 各自提交互不影响、指针独立、共享祖先；
//! 4. `checkout_materializes_and_verifies`——检出：逐字节等于提交时内容；
//!    负向：未知 revision → RevisionNotFound；块/manifest 损坏 → HashMismatch（corrupting-backend
//!    包装器走真实 `StoreBackend` trait 面）；
//! 5. `chunking_crosses_boundaries_and_dedupes`——分块：跨块边界切块、同块字节重复出现
//!    不重复存储（C||C：前 n−1 块逐字节相同 + 缝块后切点重新对齐——2n−1 个块中仅缝块
//!    新写入，其余 2n−2 全部去重；缝物理见测试内注释）；
//! 6. `chunker_is_deterministic_and_bounded`——切块正确性：同内容两次切块边界一致；
//!    大重复内容下所有块 ≤ max、除末块外 ≥ min。
//!
//! 断言全部基于 blake3 真实哈希、后端真实 put 去重逻辑与真实存储统计，无自造哈希冒充。

use lore_store::backend::{BackendStats, StoreBackend};
use lore_store::chunker::{self, CHUNK_MAX, CHUNK_MIN};
use lore_store::object::chunk_address;
use lore_store::{Commit, Error, Hash, MemBackend, Repo};

/// 确定性伪随机字节（不可压缩，保证「重复写入将实际增长存储」的对照成立）。
fn pseudo_random(len: usize, seed: u64) -> Vec<u8> {
    let mut state = seed | 1;
    let mut out = Vec::with_capacity(len);
    while out.len() < len {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        out.extend_from_slice(&state.to_le_bytes());
    }
    out.truncate(len);
    out
}

/// 对指定地址返回篡改字节的后端包装器（get 时注入损坏，put/统计全委托）——
/// 用于证明检出路径的读回哈希校验在真实 trait 面上生效。
struct CorruptingBackend {
    inner: MemBackend,
    corrupt: std::cell::Cell<Hash>,
}

impl CorruptingBackend {
    fn new(inner: MemBackend) -> Self {
        CorruptingBackend {
            inner,
            corrupt: std::cell::Cell::new(Hash::ZERO),
        }
    }

    fn corrupt(&self, address: Hash) {
        self.corrupt.set(address);
    }
}

impl StoreBackend for CorruptingBackend {
    fn get(&self, address: &Hash) -> Result<Option<Vec<u8>>, lore_store::BackendError> {
        if address == &self.corrupt.get() {
            // 字节数无关紧要：哈希必然失配。
            return Ok(Some(vec![0xDE; 64]));
        }
        self.inner.get(address)
    }

    fn put(&mut self, address: &Hash, data: &[u8]) -> Result<bool, lore_store::BackendError> {
        self.inner.put(address, data)
    }

    fn stats(&self) -> BackendStats {
        self.inner.stats()
    }
}

// ---------------------------------------------------------------------------
// 1. 内容寻址去重
// ---------------------------------------------------------------------------

#[test]
fn content_addressing_deduplicates_objects() {
    let mut repo = Repo::new(MemBackend::new());
    let content = pseudo_random(256 * 1024, 0xC0FFEE);

    let first = repo.commit(&content).expect("first commit");
    assert_eq!(first.commit.seq, 1);
    assert!(
        first.commit.parents.is_empty(),
        "root commit has no parents"
    );
    assert!(
        first.chunk_count >= 1,
        "non-empty content chunks at least once"
    );
    assert_eq!(
        first.chunks_deduplicated, 0,
        "fresh store: no dedup on first commit"
    );
    assert!(first.manifest_new, "first manifest is a new object");

    let stats_after_first = repo.stats();
    assert_eq!(
        stats_after_first.objects,
        first.chunk_count as u64 + 2, // chunks + manifest + commit
        "first commit stores chunks + manifest + commit"
    );

    // 同内容再次提交（新路径语义上无关——本子集以内容寻址，直接同内容验证）。
    let second = repo.commit(&content).expect("second commit");
    assert_eq!(second.commit.seq, 2);
    assert_eq!(
        second.commit.parents.as_slice(),
        &[first.commit.address()],
        "second commit parents the first"
    );
    assert_eq!(
        second.commit.tree, first.commit.tree,
        "identical content → identical content address (manifest)"
    );
    assert_ne!(
        second.commit.address(),
        first.commit.address(),
        "different parents → different commit address (chain advances)"
    );
    assert_eq!(
        second.chunks_deduplicated, second.chunk_count,
        "identical content: every chunk write is deduplicated"
    );
    assert!(
        !second.manifest_new,
        "identical content: manifest deduplicated"
    );

    let stats_after_second = repo.stats();
    assert_eq!(
        stats_after_second.objects,
        stats_after_first.objects + 1,
        "content objects (chunks+manifest) grow by zero; only the new commit object is stored"
    );
    assert_eq!(
        stats_after_second.put_deduplicated - stats_after_first.put_deduplicated,
        second.chunk_count as u64 + 1, // chunks + manifest
        "dedup counter counts every reused put"
    );
}

// ---------------------------------------------------------------------------
// 2. 修订链
// ---------------------------------------------------------------------------

#[test]
fn revision_chain_traverses_to_root() {
    let mut repo = Repo::new(MemBackend::new());

    let c1 = repo.commit(b"version one\n").expect("c1");
    let c2 = repo.commit(b"version two\n").expect("c2");
    let c3 = repo.commit(b"version three\n").expect("c3");
    assert_eq!(c1.commit.seq, 1);
    assert_eq!(c2.commit.seq, 2);
    assert_eq!(c3.commit.seq, 3);
    assert_eq!(c2.commit.parents.as_slice(), &[c1.commit.address()]);
    assert_eq!(c3.commit.parents.as_slice(), &[c2.commit.address()]);

    let chain = repo.history("main").expect("history");
    assert_eq!(chain.len(), 3, "chain has exactly three revisions");
    assert_eq!(chain[0].address(), c3.commit.address(), "tip first");
    assert_eq!(chain[1].address(), c2.commit.address());
    assert_eq!(chain[2].address(), c1.commit.address());
    assert_eq!(chain[0].seq, 3);
    assert_eq!(chain[1].seq, 2);
    assert_eq!(chain[2].seq, 1);
    assert_eq!(chain[0].parents.as_slice(), &[chain[1].address()]);
    assert_eq!(chain[1].parents.as_slice(), &[chain[2].address()]);
    assert!(chain[2].parents.is_empty(), "root has no parents");
    assert_eq!(
        chain[2].tree, c1.commit.tree,
        "tree matches commit content address"
    );

    // 提交不可变 + 内容寻址：地址只取决于 parents + tree（seq 不参与）。
    let recomputed = Commit {
        parents: chain[1].parents.clone(),
        tree: chain[1].tree,
        seq: 999, // 任意 seq 不影响地址
    };
    assert_eq!(
        recomputed.address(),
        chain[1].address(),
        "commit address covers parents+tree only (seq is chain metadata)"
    );

    // 空分支历史 = 空（非错误）。
    let fresh = Repo::new(MemBackend::new());
    assert!(fresh.history("main").expect("empty history").is_empty());
}

// ---------------------------------------------------------------------------
// 3. 分支
// ---------------------------------------------------------------------------

#[test]
fn branches_commit_independently() {
    let mut repo = Repo::new(MemBackend::new());

    let base = repo.commit(b"base v1\n").expect("base commit");
    let base_addr = base.commit.address();

    repo.create_branch("exp").expect("create exp");
    repo.switch_branch("exp").expect("switch to exp");
    assert_eq!(repo.current_branch(), "exp");

    let exp_content = b"exp content\n".to_vec();
    let exp_commit = repo.commit(&exp_content).expect("commit on exp");
    assert_eq!(exp_commit.commit.seq, 2, "exp continues the base seq");
    assert_eq!(exp_commit.commit.parents.as_slice(), &[base_addr]);

    repo.switch_branch("main").expect("switch back to main");
    let main_content = b"main content\n".to_vec();
    let main_commit = repo.commit(&main_content).expect("commit on main");
    assert_eq!(
        main_commit.commit.seq, 2,
        "main continues its own seq from base"
    );
    assert_eq!(main_commit.commit.parents.as_slice(), &[base_addr]);

    assert_ne!(
        exp_commit.commit.address(),
        main_commit.commit.address(),
        "independent branch commits produce different revisions"
    );

    // 指针隔离：两条链各自为 [own, base]，共享祖先。
    let exp_chain = repo.history("exp").expect("history exp");
    let main_chain = repo.history("main").expect("history main");
    assert_eq!(exp_chain.len(), 2);
    assert_eq!(main_chain.len(), 2);
    assert_eq!(exp_chain[0].address(), exp_commit.commit.address());
    assert_eq!(main_chain[0].address(), main_commit.commit.address());
    assert_eq!(exp_chain[1].address(), base_addr, "shared ancestor");
    assert_eq!(main_chain[1].address(), base_addr, "shared ancestor");

    // 检出与当前分支无关：任意 revision 均可物化。
    assert_eq!(
        repo.checkout(&exp_commit.commit.address())
            .expect("checkout exp"),
        exp_content,
        "exp tip content intact after main-side commit"
    );
    assert_eq!(
        repo.checkout(&main_commit.commit.address())
            .expect("checkout main"),
        main_content
    );

    // 负向：未知分支切换、重复建分支、空 tip 建分支——结构化错误，无静默覆盖。
    assert_eq!(
        repo.switch_branch("nope").unwrap_err(),
        Error::BranchNotFound {
            branch: String::from("nope")
        }
    );
    assert_eq!(
        repo.create_branch("exp").unwrap_err(),
        Error::BranchExists {
            branch: String::from("exp")
        }
    );
    let mut empty = Repo::new(MemBackend::new());
    assert_eq!(
        empty.create_branch("early").unwrap_err(),
        Error::BranchTipEmpty {
            branch: String::from("main")
        }
    );
}

// ---------------------------------------------------------------------------
// 4. 检出 + 哈希校验
// ---------------------------------------------------------------------------

#[test]
fn checkout_materializes_and_verifies() {
    let mut repo = Repo::new(MemBackend::new());

    let v1 = b"content version one\n".to_vec();
    let v2 = b"content version two\n".to_vec();
    let c1 = repo.commit(&v1).expect("commit v1");
    let c2 = repo.commit(&v2).expect("commit v2");

    // 检出任意历史修订 → 内容逐字节等于当时提交。
    assert_eq!(
        repo.checkout(&c1.commit.address()).expect("checkout r1"),
        v1,
        "checkout restores the exact bytes committed at r1"
    );
    assert_eq!(
        repo.checkout(&c2.commit.address()).expect("checkout r2"),
        v2,
        "checkout restores the exact bytes committed at r2"
    );

    // 负向：未知 revision → 结构化错误（无 panic）。
    let unknown = Hash::from([0xAB; 32]);
    assert_eq!(
        repo.checkout(&unknown).unwrap_err(),
        Error::RevisionNotFound { revision: unknown }
    );

    // 哈希校验：损坏块 → 块级读回校验失败（经真实 StoreBackend trait 面注入）。
    let mut corrupting = Repo::new(CorruptingBackend::new(MemBackend::new()));
    let cc1 = corrupting.commit(&v1).expect("commit on corrupting repo");
    let first_chunk = chunker::chunks(&v1).next().expect("at least one chunk");
    corrupting.backend().corrupt(chunk_address(first_chunk));
    assert_eq!(
        corrupting.checkout(&cc1.commit.address()).unwrap_err(),
        Error::HashMismatch {
            address: chunk_address(first_chunk)
        },
        "corrupted chunk bytes are detected by read-back hash verification"
    );
}

// ---------------------------------------------------------------------------
// 5. 跨块边界 + 块级去重
//
// FastCDC（累积 gear 哈希）的缝物理（经实现实测验证）：
// - 内容定义边界在相同字节序列处重现：C||C 的前 n−1 个块与单独切 C 时逐字节相同
//   （结构性保证——哈希自块起点累积，前缀字节相同 → 边界相同）；
// - EOF 切点不是内容定义切点：单独切 C 的末块（EOF 尾块）在 C||C 中与后半头部
//   合并为一个「缝块」（新内容）；
// - 缝块后的切点与单独切 C 时**重新对齐**（结构性：64 位左移回绕使缝块的掩码低
//   16 位在越过缝 ≥16 字节后完全由「后半头部对应位置」决定——与单独切 C 的匹配
//   位逐位相同；对固定种子内容经实测锁定）。因此 C||C 提交的 2n−1 个块中仅缝块
//   为新写入，其余 2n−2 个块全部去重。
// ---------------------------------------------------------------------------

#[test]
fn chunking_crosses_boundaries_and_dedupes() {
    let mut repo = Repo::new(MemBackend::new());

    let half = pseudo_random(512 * 1024, 0xBEEF);
    let chunks_half = chunker::chunks(&half).collect::<Vec<_>>();
    let n = chunks_half.len();
    assert!(n >= 2, "content crosses chunk boundaries (got {n} chunks)");

    let _first = repo.commit(&half).expect("commit first half");

    // C || C：前缀 n−1 块逐字节相同；EOF 尾块与后半头部合并为缝块 → 总块数 2n−1。
    let mut doubled = half.clone();
    doubled.extend_from_slice(&half);
    let chunks_doubled = chunker::chunks(&doubled).collect::<Vec<_>>();
    assert_eq!(
        chunks_doubled.len(),
        2 * n - 1,
        "seam merges the EOF tail with the second half's head (FastCDC accumulating gear)"
    );
    for (front, back) in chunks_doubled[..n - 1]
        .iter()
        .zip(chunks_half[..n - 1].iter())
    {
        assert_eq!(
            front, back,
            "content-defined boundaries repeat on identical bytes"
        );
        assert_eq!(
            chunk_address(front),
            chunk_address(back),
            "identical chunk bytes → identical chunk address"
        );
    }

    // 缝块后的重新对齐：doubled[n..] == 单独切 C 的 chunks_half[1..]（固定种子内容，
    // 实测锁定——见模块注释的缝物理说明）。
    for (back, front) in chunks_doubled[n..].iter().zip(chunks_half[1..].iter()) {
        assert_eq!(
            back, front,
            "post-seam chunks re-align with the standalone chunking (verified seam physics)"
        );
    }

    let stats_before = repo.stats();
    let second = repo.commit(&doubled).expect("commit doubled content");
    assert_eq!(second.chunk_count, 2 * n - 1);
    assert_eq!(
        second.chunks_deduplicated,
        2 * n - 2,
        "every chunk except the seam chunk is deduplicated (same bytes → same addresses)"
    );

    let stats_after = repo.stats();
    assert_eq!(
        stats_after.objects,
        stats_before.objects + 3, // 1 个缝块 + manifest + commit
        "storage grows only by the seam chunk + manifest + commit"
    );
    assert_eq!(
        stats_after.put_deduplicated - stats_before.put_deduplicated,
        (2 * n - 2) as u64,
        "dedup counter counts exactly the reused chunk puts"
    );
}

// ---------------------------------------------------------------------------
// 6. 切块正确性：确定性 + min/max 边界
// ---------------------------------------------------------------------------

#[test]
fn chunker_is_deterministic_and_bounded() {
    // 确定性：同内容两次切块边界一致。
    let content = pseudo_random(700 * 1024, 0xFEED);
    let first: Vec<(usize, usize)> = chunker::chunks(&content)
        .map(|c| (c.as_ptr() as usize - content.as_ptr() as usize, c.len()))
        .collect();
    let second: Vec<(usize, usize)> = chunker::chunks(&content)
        .map(|c| (c.as_ptr() as usize - content.as_ptr() as usize, c.len()))
        .collect();
    assert_eq!(
        first, second,
        "chunking is deterministic for identical input"
    );
    assert!(first.len() >= 2, "content spans multiple chunks");

    // min/max 边界：大重复内容（mask 在重复字节流上仍按 min 门控 + max 强制切）。
    let repeated = vec![0x41u8; 2 * 1024 * 1024];
    let chunks: Vec<&[u8]> = chunker::chunks(&repeated).collect();
    assert!(chunks.len() >= 2, "repeated content still chunks");
    for (i, chunk) in chunks.iter().enumerate() {
        assert!(
            chunk.len() <= CHUNK_MAX,
            "chunk {i} exceeds CHUNK_MAX: {}",
            chunk.len()
        );
        if i + 1 < chunks.len() {
            assert!(
                chunk.len() >= CHUNK_MIN,
                "non-final chunk {i} below CHUNK_MIN: {}",
                chunk.len()
            );
        }
    }
    // EOF 末块语义：末块为 min 门控后尾部余量（可小于 min，FastCDC 原语义）。
    assert!(
        chunks.last().map(|c| c.len()).unwrap_or(0) <= CHUNK_MAX,
        "final chunk bounded by CHUNK_MAX"
    );
}
