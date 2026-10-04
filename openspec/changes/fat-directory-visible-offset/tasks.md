## 1. 可见directory offset修正（已实施）

- [x] 1.1 复核FileOps与Ram/FAT/fake backend的返回列表合同，保留真实子目录的五offset错误观察。
- [x] 1.2 在FAT adapter中只对未过滤的可见entry计算skip，保留原顺序、kind及backend错误出口。
- [x] 1.3 增加root/子目录、0/中间/最后/末尾/超大offset回归，逐项检查完整列表及点目录项不公开。
- [x] 1.4 运行feature-gated定向回归与既有fs/FAT corpus，记录真实测试而非构建数量，清理专属缓存。
- [x] 1.5 完成OpenSpec strict、consumer与范围检查，不推进formal VFS、FAT保留或M1运行状态。验证见 [evidence/results.md](evidence/results.md)。
