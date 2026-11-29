//! JVM 车道切源压测：连续 20 次在同一个夹具站点上切换分类/详情，验证
//! 宿主池只起 1 个宿主、无失败、`shutdown_all()` 后无残留。
//!
//! 默认 `#[ignore]`（会真的拉起 JVM，约 1–3 s），用下面命令跑：
//! `cargo test -p vbox_core --test jvm_soak -- --ignored --nocapture`

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::json;
use vbox_core::model::Site;
use vbox_core::model::TvConfig;
use vbox_core::spider::catvod::jvm;

fn fixture_jar() -> Option<PathBuf> {
    let jar =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../jvm/build/fixtures/test-spider.jar");
    jar.is_file().then_some(jar)
}

fn file_url(path: &Path) -> String {
    format!("file:///{}", path.display().to_string().replace('\\', "/"))
}

fn fixture_site(jar: &Path) -> Site {
    Site {
        key: "soak".into(),
        name: "压测夹具".into(),
        api: "csp_TestSpider".into(),
        kind: 3,
        jar: file_url(jar),
        ext: Some(json!("")),
        ..Default::default()
    }
}

#[test]
#[ignore = "会真拉起 JVM，按需用 --ignored 跑"]
fn soak_twenty_rounds_reuses_one_host() {
    let Some(jar) = fixture_jar() else {
        eprintln!("跳过：没有夹具 jar（先 node scripts/build-jvm.mjs --fixtures）");
        return;
    };
    if vbox_jvm::Runtime::locate().is_none() {
        eprintln!("跳过：没有 JRE 运行时（先 npm run build:jvm && npm run fetch:jre）");
        return;
    }
    let cfg = TvConfig::default();
    let site = fixture_site(&jar);
    jvm::shutdown_all();

    let started = std::time::Instant::now();
    for round in 1..=20 {
        let cats = jvm::list_categories(&cfg, &site).unwrap_or_else(|e| {
            panic!("第 {round} 轮 list_categories 失败：{e:?}");
        });
        assert!(!cats.is_empty(), "第 {round} 轮分类为空");
        let videos = jvm::list_videos(&cfg, &site, &cats[0].type_id, 1)
            .unwrap_or_else(|e| panic!("第 {round} 轮 list_videos 失败：{e:?}"));
        assert!(!videos.is_empty(), "第 {round} 轮列表为空");
        let _ = jvm::get_detail(&cfg, &site, &videos[0].id)
            .unwrap_or_else(|e| panic!("第 {round} 轮 get_detail 失败：{e:?}"));
    }
    let elapsed = started.elapsed();

    let stats = jvm::stats();
    eprintln!(
        "压测完成：20 轮 / {:.0} ms；池 hosts={} spawns={} hits={} calls={} failures={}",
        elapsed.as_secs_f64() * 1000.0,
        stats.hosts,
        stats.spawns,
        stats.hits,
        stats.calls,
        stats.failures
    );
    assert_eq!(stats.failures, 0, "压测期间不应有失败调用");
    assert!(stats.hosts <= 1, "同一个 jar+ext 只应常驻 1 个宿主，实际 {}", stats.hosts);
    assert!(stats.calls >= 60, "20 轮 × 3 次调用，实际 calls={}", stats.calls);

    jvm::shutdown_all();
    let after = jvm::stats();
    assert_eq!(after.hosts, 0, "shutdown_all 之后宿主池应为空，实际 {}", after.hosts);
    assert_eq!(jvm::session_count(), 0, "shutdown_all 后不应有播放会话");
}

/// 同一只 jar 的不同 ext 默认**共用一个宿主**（冷启动只付一次），且能并发服务。
#[test]
#[ignore = "会真拉起 JVM，按需用 --ignored 跑"]
fn different_ext_sites_share_one_host_concurrently() {
    let Some(jar) = fixture_jar() else {
        eprintln!("跳过：没有夹具 jar（先 node scripts/build-jvm.mjs --fixtures）");
        return;
    };
    if vbox_jvm::Runtime::locate().is_none() {
        eprintln!("跳过：没有 JRE 运行时（先 npm run build:jvm && npm run fetch:jre）");
        return;
    }
    let cfg = TvConfig::default();
    let mut a = fixture_site(&jar);
    a.key = "soak-a".into();
    a.ext = Some(json!("{\"v\":1}"));
    let mut b = fixture_site(&jar);
    b.key = "soak-b".into();
    b.ext = Some(json!("{\"v\":2}"));
    jvm::shutdown_all();

    let handles: Vec<_> = [a, b]
        .into_iter()
        .map(|site| {
            let cfg = cfg.clone();
            std::thread::spawn(move || {
                for _ in 0..3 {
                    let cats = jvm::list_categories(&cfg, &site)
                        .unwrap_or_else(|e| panic!("并发取分类失败：{e:?}"));
                    assert!(!cats.is_empty(), "并发取分类为空");
                }
            })
        })
        .collect();
    for handle in handles {
        handle.join().expect("并发线程 panic");
    }

    let stats = jvm::stats();
    eprintln!("并发共享：{stats:?}");
    assert_eq!(stats.spawns, 1, "同 jar 不同 ext 应共用一个宿主：{stats:?}");
    assert_eq!(stats.hosts, 1, "同 jar 只应常驻 1 个宿主：{stats:?}");
    assert_eq!(stats.failures, 0, "并发共享宿主不应有失败：{stats:?}");
    jvm::shutdown_all();
}

/// 「订阅准备」：下载 → 转换 → 宿主预热 → 留在池里（P2 的验收口径）。
#[test]
#[ignore = "会真拉起 JVM，按需用 --ignored 跑"]
fn prepare_converts_and_keeps_host_warm() {
    let Some(jar) = fixture_jar() else {
        eprintln!("跳过：没有夹具 jar（先 node scripts/build-jvm.mjs --fixtures）");
        return;
    };
    if vbox_jvm::Runtime::locate().is_none() {
        eprintln!("跳过：没有 JRE 运行时（先 npm run build:jvm && npm run fetch:jre）");
        return;
    }
    let mut cfg = TvConfig::default();
    cfg.sites.push(fixture_site(&jar));
    jvm::shutdown_all();

    let report = jvm::prepare(&cfg);
    eprintln!("准备报告：{report:?}");
    assert!(!report.skipped, "首次准备不应被并发闸门跳过");
    assert_eq!(report.jars.len(), 1, "同一只 jar 只准备一次：{report:?}");
    assert!(report.jars[0].ok, "准备应成功：{report:?}");
    assert!(report.jars[0].error.is_none(), "准备不应有错误：{report:?}");
    assert!(!report.jars[0].product.is_empty());
    let snap = jvm::prepare_progress();
    assert!(!snap.running, "准备结束后 running 应为 false：{snap:?}");
    assert_eq!(snap.total, 1, "进度快照应保留本次 jar：{snap:?}");
    assert_eq!(snap.sites, 1, "覆盖站点数应为 1：{snap:?}");
    assert_eq!(snap.jars[0].sites, 1);
    assert_eq!(snap.finished, 1, "完成的 jar 数应为 1：{snap:?}");
    assert_eq!(snap.jars[0].stage, "done", "成功阶段应为 done：{snap:?}");
    assert!(snap.jars[0].ok);
    let stats = jvm::stats();
    assert_eq!(stats.hosts, 1, "准备完成后宿主应留在池里：{stats:?}");
    jvm::shutdown_all();
}

/// 准备期间能观察到中间阶段（设置页进度条的数据源）。
#[test]
#[ignore = "会真拉起 JVM，按需用 --ignored 跑"]
fn prepare_reports_intermediate_stages() {
    let Some(jar) = fixture_jar() else {
        eprintln!("跳过：没有夹具 jar（先 node scripts/build-jvm.mjs --fixtures）");
        return;
    };
    if vbox_jvm::Runtime::locate().is_none() {
        eprintln!("跳过：没有 JRE 运行时（先 npm run build:jvm && npm run fetch:jre）");
        return;
    }
    let mut cfg = TvConfig::default();
    cfg.sites.push(fixture_site(&jar));
    jvm::shutdown_all();

    let runner = cfg.clone();
    let handle = std::thread::spawn(move || jvm::prepare(&runner));
    let mut seen: Vec<String> = Vec::new();
    let mut started = false;
    for _ in 0..600 {
        let snap = jvm::prepare_progress();
        // 忽略上一轮留下的快照：必须等这一轮真正开始（running=true）再收集阶段。
        if snap.running {
            started = true;
        }
        if started {
            for item in &snap.jars {
                if !seen.iter().any(|s| s == &item.stage) {
                    seen.push(item.stage.clone());
                }
            }
            if !snap.running {
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let report = handle.join().expect("准备线程 panic");
    eprintln!("观察到的阶段：{seen:?}；报告：{report:?}");
    assert!(started, "应观察到 running=true 的准备过程");
    assert!(report.jars[0].ok, "准备应成功：{report:?}");
    assert!(
        seen.iter().any(|s| matches!(s.as_str(), "download" | "convert" | "warm")),
        "应至少观察到一次中间阶段（不是只有 pending/done）：{seen:?}"
    );
    jvm::shutdown_all();
}
