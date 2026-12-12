# 构建缓存位置

本机已有全局Cargo配置 `/root/.cargo/config.toml`：

```toml
[build]
target-dir = "/mnt/wsl-cache/cargo-target"
```

`/mnt/wsl-cache`是独立的ext4缓存盘。`tools/build/release.sh`现通过`cargo metadata`获取真实target目录，不再自行设置项目内默认`CARGO_TARGET_DIR`，因此尊重环境、项目与全局Cargo配置。脚本依赖开发机Python3解析metadata JSON；发布二进制不依赖Python。

此前显式指定在项目内的约14GiB构建缓存，已移动到 `/mnt/wsl-cache/heapdump-rs/project-target-20261212`。项目 `target` 保留为指向该目录的符号链接，旧开发工具及已记录的构建路径仍可找到文件。后续未显式覆盖的Cargo构建使用全局 `/mnt/wsl-cache/cargo-target`。

迁移在P0/W1测量窗口结束后进行；冻结二进制SHA保持不变。dump、数据库、perf trace和原始测量证据未删除，性能数据文件仍位于原来的root ext4，以避免更换数据盘影响对照。迁移前仅清理305个已核对的旧DuckDB编译对象`.o`（2,589,661,792字节），清理发生于P0阶段并已记录，没有丢弃任何样本。

通用复跑：

```sh
cargo metadata --no-deps --format-version 1 --locked
cargo test --workspace --locked -j2
tools/build/release.sh
```

发布脚本会打印实际输出位置；若有自定义target-dir，不应假定二进制在项目`target/release`。CI显式使用其runner内`target/native`，不依赖本机WSL挂载。
