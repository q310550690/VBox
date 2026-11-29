//! 多站并行搜索基准（对齐 App 搜索页 `collect_search(all)` 口径），带逐站进度。
//!
//! 用法：
//!   cargo run --example searchall -- --config <path|url> --keyword <词> \
//!       [--threads 8] [--limit-sites 200]
//!
//! 每站完成即打印 `SITE key ok/n hits ms`，最后打印汇总 `SEARCH ...`。

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use vbox_core::load_config;

fn arg_value(name: &str) -> Option<String> {
    let args: Vec<String> = std::env::args().collect();
    let mut i = 1;
    while i < args.len() {
        if args[i] == name {
            return args.get(i + 1).cloned();
        }
        i += 1;
    }
    None
}

fn main() {
    let config = arg_value("--config").expect("缺少 --config");
    let keyword = arg_value("--keyword").expect("缺少 --keyword");
    let threads: usize = arg_value("--threads")
        .and_then(|v| v.parse().ok())
        .unwrap_or(8)
        .max(1);
    let limit_sites: usize = arg_value("--limit-sites")
        .and_then(|v| v.parse().ok())
        .unwrap_or(200)
        .max(1);

    let api = arg_value("--api").unwrap_or_else(|| "site".to_string());
    let cfg = Arc::new(load_config(&config).expect("加载配置失败"));
    // --prewarm：模拟 App 启动时后台预热宿主，再跑搜索（验证冷启动被藏到搜索之前）。
    if std::env::args().any(|a| a == "--prewarm") {
        let started = Instant::now();
        match vbox_core::spider::catvod::jvm::prewarm(&cfg) {
            Ok(key) => println!(
                "PREWARM ok site={:?} elapsed_ms={}",
                key,
                started.elapsed().as_millis()
            ),
            Err(e) => println!(
                "PREWARM failed {e:?} elapsed_ms={}",
                started.elapsed().as_millis()
            ),
        }
    }
    let mut sites: Vec<_> = cfg
        .sites
        .iter()
        .filter(|s| s.searchable() && s.kind != -1)
        .cloned()
        .collect();
    if let Some(list) = arg_value("--sites") {
        let wanted: Vec<String> = list
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        sites.retain(|site| wanted.iter().any(|w| w == &site.key));
    }
    if sites.len() > limit_sites {
        sites.truncate(limit_sites);
    }
    let total_sites = sites.len();
    let queue = Arc::new(Mutex::new(sites.into_iter().collect::<VecDeque<_>>()));
    let hits = Arc::new(Mutex::new(Vec::<String>::new()));

    if api == "all" {
        // 连跑两轮：第一轮含宿主冷启动（对齐「刚启动 App 后第一次搜索」），
        // 第二轮复用池里的宿主（对齐「已经搜过一次」）。两轮都受 15s 总超时约束。
        for round in 1..=2 {
            let started = Instant::now();
            let hits =
                vbox_core::search::search_all_with_threads(&cfg, &keyword, limit_sites, 15_000, threads);
            let elapsed = started.elapsed();
            let mut per_site: std::collections::BTreeMap<&str, usize> =
                std::collections::BTreeMap::new();
            for hit in &hits {
                *per_site.entry(hit.site_key.as_str()).or_insert(0) += 1;
            }
            println!(
                "SEARCH_ALL round={} sites={} hit_sites={} hits={} threads={} elapsed_ms={}",
                round,
                total_sites,
                per_site.len(),
                hits.len(),
                threads,
                elapsed.as_millis()
            );
            for (site, count) in per_site.iter().take(15) {
                println!("  {site}\t{count}");
            }
        }
        vbox_core::spider::catvod::jvm::shutdown_all();
        return;
    }

    let started = Instant::now();
    let started_at = started;
    let mut handles = Vec::new();
    for _ in 0..threads {
        let cfg = Arc::clone(&cfg);
        let queue = Arc::clone(&queue);
        let hits = Arc::clone(&hits);
        let keyword = keyword.clone();
        let started_at = started_at;
        handles.push(std::thread::spawn(move || loop {
            let site = { queue.lock().ok().and_then(|mut q| q.pop_front()) };
            let Some(site) = site else { break };
            let t0 = Instant::now();
            let result = vbox_core::search::search_site(&cfg, &site, &keyword, false);
            let ms = t0.elapsed().as_millis();
            match result {
                Ok(items) => {
                    println!(
                        "SITE {:<12} ok   hits={:<3} ms={} at={}",
                        site.key,
                        items.len(),
                        ms,
                        started_at.elapsed().as_millis()
                    );
                    if !items.is_empty() {
                        hits.lock().unwrap().push(site.key.clone());
                    }
                }
                Err(err) => println!(
                    "SITE {:<12} FAIL       ms={} at={} {}",
                    site.key,
                    ms,
                    started_at.elapsed().as_millis(),
                    err
                ),
            }
        }));
    }
    for handle in handles {
        let _ = handle.join();
    }
    let hit_sites = hits.lock().map(|h| h.len()).unwrap_or(0);
    println!(
        "SEARCH sites={} hit_sites={} threads={} elapsed_ms={}",
        total_sites,
        hit_sites,
        threads,
        started.elapsed().as_millis()
    );
    // 基准跑完就关掉池里的宿主：否则子 JVM 会一直挂着，脚本/CI 会等很久才退出。
    vbox_core::spider::catvod::jvm::shutdown_all();
}
