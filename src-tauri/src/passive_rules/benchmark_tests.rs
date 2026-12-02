use super::*;
use crate::models::{infer_task_category, ReminderCategory, TaskSource};
use chrono::DateTime;

/// 误报样本与 6 场景分类准确率基准测试集（19 条真实/高频样本）
#[test]
fn passive_routing_benchmark_zero_false_positives_and_full_category_recall() {
    let now = DateTime::parse_from_rfc3339("2026-11-25T15:30:00+08:00").unwrap();
    let policy = PassiveRoutingPolicy::default();

    struct NegSample<'a> {
        name: &'a str,
        source: TaskSource,
        text: &'a str,
        url: Option<&'a str>,
        title: Option<&'a str>,
    }

    let negatives = [
        NegSample {
            name: "1. B站直播间弹幕噪音(学妹歌杂)",
            source: TaskSource::PassiveBrowser,
            text: "学妹歌杂 直播间\n落花Lorain : 试试学妹返场\n欢迎来到直播间，投喂礼物抽盲盒\n每日签到积分抽奖",
            url: Some("https://live.bilibili.com/1734605793?live_from=85001"),
            title: Some("学妹歌杂 - 夏烟Mist - 哔哩哔哩直播，二次元弹幕直播平台"),
        },
        NegSample {
            name: "2. B站时政新闻视频(民主党彻查黄仁勋)",
            source: TaskSource::PassiveBrowser,
            text: "民主党：全力彻查黄仁勋，指责特朗普急于让黄仁勋复职\n04:12 / 09:30\n评论区：期待后续",
            url: Some("https://www.bilibili.com/video/BV1politic99/"),
            title: Some("民主党：全力彻查黄仁勋，指责特朗普急于让黄仁勋复职 - 哔哩哔哩"),
        },
        NegSample {
            name: "3. B站股票财经人物新闻视频(黄仁勋回归)",
            source: TaskSource::PassiveBrowser,
            text: "NVIDIA：黄仁勋回归\n07:25 装机猿锐评完黄仁勋这波复职：先放黑料再补仓，股民震撼",
            url: Some("https://www.bilibili.com/video/BV1K7yozPEoQ/"),
            title: Some("NVIDIA：黄仁勋回归_哔哩哔哩_bilibili"),
        },
        NegSample {
            name: "4. Antigravity IDE 对话正文讨论配额",
            source: TaskSource::PassiveScreen,
            text: "· 在这里讨论配额刷新问题：昨天 Antigravity 额度将在 13小时后 重置，我们要把 4200s 防抖加进去。\n1. 这是列表讨论示例",
            url: None,
            title: Some("Capsule Reminder Technical Spec - Antigravity"),
        },
        NegSample {
            name: "5. 本地 Word 旅游攻略文档",
            source: TaskSource::PassiveScreen,
            text: "北京3天2晚亲子游攻略\n上午故宫博物院务必提前7天晚20:00抢票，预计明年推出新路线敬请期待",
            url: None,
            title: Some("北京3天2晚亲子游攻略_小学三年级女生.docx - 受保护的视图 - Word Preview"),
        },
        NegSample {
            name: "6. 私有 Gemini 会话讨论新闻(非用量页)",
            source: TaskSource::PassiveBrowser,
            text: "请帮我总结一下这款手机暂未上市的消息，预计明年发布",
            url: Some("https://gemini.google.com/app/3d0582c45065eca4"),
            title: Some("新品讨论 - Google Gemini"),
        },
        NegSample {
            name: "7. B站普通科普视频版本号3.8与历史发布时间",
            source: TaskSource::PassiveScreen,
            text: "首页 番剧 直播\n【科技补全129】Claude 3.8 表现惊艳\n2026-03-08 10:00 发布于上海\n04:30 / 12:15",
            url: Some("https://bilibili.com/video/BV1yeyhzxET4/"),
            title: Some("【科技补全129】Claude 3.8 - 哔哩哔哩"),
        },
        NegSample {
            name: "8. 纯天气预报无行动词",
            source: TaskSource::PassiveScreen,
            text: "天气预报：明天下午3点气温24度，微风多云，湿度52%",
            url: None,
            title: Some("天气"),
        },
        NegSample {
            name: "9. 普通在售京东商品含优惠券/满减/国补不盯梢",
            source: TaskSource::PassiveBrowser,
            text: "Apple iPhone 16 Pro 现货直发 领券立减300元 享国补以旧换新百亿补贴 评价返现",
            url: Some("https://item.jd.com/1000888999.html"),
            title: Some("Apple iPhone 16 Pro - 京东"),
        },
        NegSample {
            name: "10. 搜索引擎/GitHub/B站首页低信号页面",
            source: TaskSource::PassiveBrowser,
            text: "2026年双十一活动攻略，今天下午3点开始限时抢购优惠券",
            url: Some("https://www.baidu.com/s?wd=双十一攻略"),
            title: Some("双十一攻略_百度搜索"),
        },
        NegSample {
            name: "11. 网页出现口语“等下看一下/稍后联系/10点开始”不误触",
            source: TaskSource::PassiveBrowser,
            text: "欢迎来到产品帮助中心：提交工单后工程师会稍后联系，今天10点开始维护，等下看一下",
            url: Some("https://help.example-saas.com/docs"),
            title: Some("帮助中心 - 文档"),
        },
    ];

    let mut false_positives = Vec::new();
    for s in &negatives {
        if let Some(out) = build_local_passive_suggestion_with_policy(
            s.source,
            s.text,
            s.url,
            s.title,
            &policy,
            now,
            &[],
        ) {
            if out.worth_watching {
                false_positives.push(format!("{}: {:?}", s.name, out.task.map(|t| t.title)));
            }
        }
    }
    assert!(
        false_positives.is_empty(),
        "负样本零误报率不达标，误报列表：{false_positives:?}"
    );

    struct PosSample<'a> {
        name: &'a str,
        source: TaskSource,
        text: &'a str,
        url: Option<&'a str>,
        title: Option<&'a str>,
        expected_category: ReminderCategory,
        expected_force_pending: bool,
    }

    let positives = [
        PosSample {
            name: "1. Chrome Gemini /usage 额度页",
            source: TaskSource::PassiveBrowser,
            text: "用量限额 PRO\n当前用量 已使用 94%\n重置时间：19:01\n每周限额 已使用 26%\n重置时间：11月30日11:01",
            url: Some("https://gemini.google.com/usage?is_sa=1"),
            title: Some("用量 - Google Chrome"),
            expected_category: ReminderCategory::AiQuota,
            expected_force_pending: false,
        },
        PosSample {
            name: "2. Gemini 视频生成冷却恢复",
            source: TaskSource::PassiveBrowser,
            text: "目前视频生成次数已用完\n视频生成次数将于 11月25日18:01 恢复。你也可以升级方案，直接继续使用。",
            url: Some("https://gemini.google.com/app/3d0582c45065eca4"),
            title: Some("Google Gemini"),
            expected_category: ReminderCategory::AiQuota,
            expected_force_pending: false,
        },
        PosSample {
            name: "3. Antigravity 多模型额度弹窗",
            source: TaskSource::PassiveScreen,
            text: "用量\nGemini 模型\n5小时限额 0% 可用\n1小时15分钟后重置\nClaude 与 GPT 模型\n5小时限额 100% 可用",
            url: None,
            title: Some("Antigravity"),
            expected_category: ReminderCategory::AiQuota,
            expected_force_pending: false,
        },
        PosSample {
            name: "4. WinRT OCR 折行额度倒计时(4h 30m)",
            source: TaskSource::PassiveScreen,
            text: "日 Gemini 用量管理 - Google AI Studio\nGemini P ro 5 小时额度限制，将在 4 小时30分钟后刷新 Resets in 4h\n30m",
            url: None,
            title: Some("Gemini 用量管理 - Google AI Studio"),
            expected_category: ReminderCategory::AiQuota,
            expected_force_pending: false,
        },
        PosSample {
            name: "5. 线上腾讯会议待办",
            source: TaskSource::PassiveScreen,
            text: "张三: 今天下午16:30开腾讯会议技术评审",
            url: None,
            title: Some("微信"),
            expected_category: ReminderCategory::MeetingTodo,
            expected_force_pending: false,
        },
        PosSample {
            name: "6. 线下需求评审会",
            source: TaskSource::PassiveScreen,
            text: "李四: 明天下午15:30到3号会议室开需求评审会，别忘了带上文档",
            url: None,
            title: Some("QQ"),
            expected_category: ReminderCategory::MeetingTodo,
            expected_force_pending: false,
        },
        PosSample {
            name: "7. 模糊口语待办(需澄清)",
            source: TaskSource::PassiveClipboard,
            text: "老板: 等下开会先对齐一下上线排期",
            url: None,
            title: Some("钉钉"),
            expected_category: ReminderCategory::FuzzyTodo,
            expected_force_pending: true,
        },
        PosSample {
            name: "8. B站周年庆抢购活动",
            source: TaskSource::PassiveBrowser,
            text: "B站周年庆典 2027年11月25日 20:00 限时抢购大额优惠券",
            url: Some("https://www.bilibili.com/blackboard/era/promo2027"),
            title: Some("B站周年福利夜"),
            expected_category: ReminderCategory::PromoEvent,
            expected_force_pending: false,
        },
        PosSample {
            name: "9. 论坛无钟点每日签到(降级待确认)",
            source: TaskSource::PassiveBrowser,
            text: "首页 每日签到 积分任务",
            url: Some("https://example-forum.org/forum.php"),
            title: Some("【新提醒】技术论坛 - 讨论区"),
            expected_category: ReminderCategory::RecurringCheckin,
            expected_force_pending: true,
        },
        PosSample {
            name: "10. 有明确时刻每日签到",
            source: TaskSource::PassiveScreen,
            text: "每天 08:30 记得来每日签到领福利",
            url: Some("https://www.bilibili.com/checkin"),
            title: Some("B站每日签到领福利"),
            expected_category: ReminderCategory::RecurringCheckin,
            expected_force_pending: false,
        },
        PosSample {
            name: "11. B站数码硬件未上市前瞻监控",
            source: TaskSource::PassiveBrowser,
            text: "实测参数抢先看，RTX 5070 Ti 暂未上市，预计下月发售",
            url: Some("https://bilibili.com/video/BV1hardware99"),
            title: Some("【极客湾】RTX 5070 Ti 评测前瞻 - 哔哩哔哩"),
            expected_category: ReminderCategory::ProductWatch,
            expected_force_pending: false,
        },
    ];

    for p in &positives {
        let out = build_local_passive_suggestion_with_policy(
            p.source,
            p.text,
            p.url,
            p.title,
            &policy,
            now,
            &[],
        )
        .unwrap_or_else(|| panic!("正样本漏报：{}", p.name));
        assert!(out.worth_watching, "正样本未触发：{}", p.name);
        assert_eq!(
            out.force_pending_confirm, p.expected_force_pending,
            "正样本 force_pending 不一致：{}",
            p.name
        );
        let task = out.task.expect("正样本应包含 task");
        assert_eq!(
            infer_task_category(&task),
            p.expected_category,
            "正样本分类错误：{} (title={})",
            p.name,
            task.title
        );
    }
}
