use crate::models::{compute_task_fingerprint, sha256_hex, TaskSource};
use chrono::Local;
use regex::Regex;
use std::sync::OnceLock;
use std::time::Duration;
use tauri::{AppHandle, Manager};

/// 通过本地 0 Token 两级初筛的剪贴板候选信号
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipboardSignal {
    pub text: String,
    pub url: Option<String>,
    pub matched_reason: String,
}

fn re_sensitive_token() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)(sk-[a-z0-9_\-]{16,}|gh[ps]_[a-z0-9]{20,}|bearer\s+[a-z0-9\._\-]{16,}|eyJ[a-z0-9_-]{10,}\.[a-z0-9_-]{10,}\.[a-z0-9_-]{10,})",
        )
        .unwrap()
    })
}

fn re_commerce_release_url() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)https?://[A-Za-z0-9\-._~:/?#\[\]@!$&()*+,;=%]*(?:item\.jd\.com|detail\.tmall\.com|taobao\.com|pinduoduo\.com|yangkeduo\.com|smzdm\.com|bilibili\.com/(?:blackboard|festival|checkin|activity)|mall\.bilibili\.com|shop\.mihoyo\.com|hoyolab\.com|epicgames\.com|amazon\.|mi\.com|vmall\.com|apple\.com/(?:cn/)?(?:shop|store)|kickstarter\.com|indiegogo\.com|damai\.cn|maoyan\.com|showstart\.com|store\.steampowered\.com|product|goods|pre-order|preorder|release|blackboard)[A-Za-z0-9\-._~:/?#\[\]@!$&()*+,;=%]*",
        )
        .unwrap()
    })
}

/// 识别视频播放/直播/音乐/图文资讯与社区页面 URL（交由媒体专属高信噪比过滤器识别数码新品/降价/发售，拦截日常科普与评论噪音）
pub fn is_passive_media_or_news_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return false;
    }
    const MEDIA_PATTERNS: &[&str] = &[
        "bilibili.com/video/",
        "bilibili.com/bangumi/play/",
        "bilibili.com/list/",
        "bilibili.com/read/",
        "bilibili.com/opus/",
        "live.bilibili.com/",
        "b23.tv/bv",
        "youtube.com/watch",
        "youtu.be/",
        "douyin.com/video/",
        "v.qq.com/x/cover",
        "iqiyi.com/v_",
        "youku.com/v_show",
        "twitch.tv/",
        "douyu.com/",
        "huya.com/",
        "music.163.com",
        "y.qq.com",
        "zhihu.com",
        "ithome.com",
        "sspai.com",
        "mydrivers.com",
        "mp.weixin.qq.com",
        "xiaohongshu.com",
        "weibo.com",
    ];
    MEDIA_PATTERNS.iter().any(|p| lower.contains(p))
}

fn re_media_product_intent_kw() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)(暂未上市|敬请期待|即将发售|即将上市|即将开售|即将发布|预计.{0,8}(?:上市|发售|发布|开售|开卖)|正式开售|正式发售|开启预售|开启预约|预售开启|到货通知|降价提醒|等降价|补货通知|二开|回流票|coming soon|pre-order|preorder|release date|notify me|restock|out of stock)",
        )
        .unwrap()
    })
}

fn re_media_release_time_cue() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)(?:\d{1,2}\s*月\s*\d{1,2}\s*[日号]|今晚|明晚|明天|后天).*(?:开抢|抢购|秒杀|发售|开售|正式开卖|预售|首销|放票|开服|公测|定档|前瞻直播|直播预告)",
        )
        .unwrap()
    })
}

/// 识别并剔除浏览器/视频站顶部导航拼接栏、播放器进度条及历史发布/播放元数据行
pub fn is_ui_chrome_or_metadata_line(line: &str) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return false;
    }
    const NAV_TOKENS: &[&str] = &[
        "首页",
        "番剧",
        "直播",
        "游戏中心",
        "会员购",
        "漫画",
        "赛事",
        "动态",
        "历史",
        "创作中心",
        "投稿",
        "大会员",
        "下载客户端",
    ];
    let nav_hits = NAV_TOKENS
        .iter()
        .filter(|tok| trimmed.contains(*tok))
        .count();
    if nav_hits >= 3 {
        return true;
    }

    static RE_MEDIA_META: OnceLock<Regex> = OnceLock::new();
    let re_meta = RE_MEDIA_META.get_or_init(|| {
        Regex::new(
            r"(?i)(?:\b\d{1,2}:\d{2}\s*/\s*\d{1,2}:\d{2}\b|未经作者授权|禁止转载|\d+(?:\.\d+)?万?\s*次?播放|\d+\s*人在看|IP\s*属地|发布于|发表于|更新于|编辑于|投稿于|上映于|创建于|^\s*\d+\s*(?:分钟|小时|天|个月|年)前(?:\s*(?:更新|发布|发表|投稿|评论|回复))?\s*$)",
        )
        .unwrap()
    });
    re_meta.is_match(trimmed)
}

fn re_any_url() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"https?://[A-Za-z0-9\-._~:/?#\[\]@!$&()*+,;=%]+").unwrap())
}

fn re_weak_intent_kw() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)(暂未上市|敬请期待|即将发售|即将上市|即将开售|即将发布|预计.{0,8}(?:上市|发售|发布|开售|开卖)|开启预售|开启预约|预售开启|到货通知|降价提醒|等降价|补货通知|开抢|开售时间|发售日|放票|二开|回流票|放票通知|限时抢购|超级秒杀|限时秒杀|活动预告|福利夜|前瞻特别节目|前瞻直播|直播预告|每日签到|天天签到|打卡领|报名截止|缴费截止|截稿|维护结束|开服时间|公测开启|开奖时间|中签公布|coming soon|pre-order|preorder|notify me|out of stock|drop\s+at|launches?\s+on|release\s+date|restock|flash\s+sale|waitlist|maintenance\s+ends?)",
        )
        .unwrap()
    })
}

fn re_explicit_time_cue() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)(?:\d{1,2}\s*月\s*\d{1,2}\s*[日号]|今晚|明晚|明天|后天|每日|每天|天天|每周[一二三四五六日天]).*(?:\d{1,2}[:：点时]\d{0,2}|活动开始|活动预告|限时活动|福利夜|福利社|限时福利|优惠券|限时优惠|折扣|领券|开抢|抢购|抢票|签到|打卡|抽奖|前瞻|直播预告|发售|开售|开服|放票|预约|报名|截止)",
        )
        .unwrap()
    })
}

fn re_quota_refresh_kw() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)(额度刷新|额度重置|配额刷新|配额重置|用量刷新|用量重置|刷新额度|重置额度|恢复额度|配额恢复|额度恢复|下次刷新|下次重置|冷却结束|用量限额|当前用量|每周限额|每日限额|周期限额|调用限额|请求限额|使用限额|小时限额|日限额|周限额|月限额|免费额度|免费次数|对话额度|对话次数|提问次数|生图次数|生成次数|请求次数|调用次数|积分刷新|点数刷新|体力恢复|能量恢复|次数恢复|次数重置|冷却中|冷却时间|距离下次|下次恢复|下次发放|限流|频率限制|速率限制|已用完|额度不足|次数已用完|配额已满|达到限制|超限|重置时间|刷新时间|恢复时间|下次可用|额度将于|配额将于|用量将于|剩余额度|剩余配额|剩余用量|剩余次数|已达.{0,6}上限|达到.{0,6}上限|使用上限|用量限制|\d+\s*(?:个)?小时.{0,8}(?:后)?(?:刷新|重置|恢复)|\d+\s*分钟.{0,6}(?:后)?(?:刷新|重置|恢复)|hourly\s+limit|daily\s+limit|token\s+limit|credit\s+reset|credits?\s+reset|refills?\s+(?:in|at)|renews?\s+(?:in|at|on)|cooldown\s+(?:ends?|in)|wait\s+\d+\s*(?:h|hr|m|min)|come\s+back\s+(?:in|at)|reset\s+time|current\s+usage|weekly\s+limit|usage\s+cap|message\s+limit|limit\s+reached|out\s+of\s+(?:messages|credits|usage)|resets?\s+in\s+\d+|resets?\s+at\s+\d+|refresh(?:es)?\s+in\s+\d+|refresh(?:es)?\s+at\s+\d+|try\s+again\s+in\s+\d+|available\s+again\s+in\s+\d+|quota\s+reset|usage\s+limit|rate\s+limit|limit\s+resets?)",
        )
        .unwrap()
    })
}

fn re_todo_time_cue() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)(?:\d{1,2}\s*月\s*\d{1,2}\s*[日号]|\d{1,2}[/-]\d{1,2}\s+\d{1,2}[:：]\d{2}|今[天日早晚]|明[天日早晚]|后天|大后天|(?:这|本|下)?周[一二三四五六日天]|星期[一二三四五六日天]|每日|每天|天天|每周[一二三四五六日天]|月底|下班前|\d{1,2}\s*[:：]\s*\d{2}|\d{1,2}\s*点(?:半|\d{1,2}分?)?(?:前|之前)?|(?:凌晨|早上?|早晨|清晨|上午|中午|下午|傍晚|晚上?|今晚|明晚|明天|今早|明早)\s*[一二两三四五六七八九十]{1,3}\s*点(?:半|[一二三四五]?十[一二三四五六七八九]?分?|\d{1,2}分?)?(?:前|之前)?|\d+\s*(?:个)?小时(?:后|之后)|\d+\s*分钟(?:后|之后)|半\s*(?:个)?小时(?:后|之后)|一刻钟(?:后|之后)|\d+\s*(?:天|周)(?:后|之后))",
        )
        .unwrap()
    })
}

fn re_todo_action_kw() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)(开会|会议|评审|面试|答辩|汇报|培训|上课|考试|体检|值班|提交|上交|交一下|发给我|发我|发一下|发送|回复|回电话|回电|联系|审批|签字|签署|报销|填写|填报|打卡|周报|日报|月报|取快递|拿快递|缴费|还款|续费|到期|截止|ddl|deadline|看一下|看下|审一下|核对|确认一下|对一下|过一下|对齐|同步一下|碰一下|演示|上线|发布|发版|部署|提测|验收|复盘|讲座|挂号|复查|接人|接机|接站|值机|登机|集合|聚餐|约饭|交作业|抢课|选课|交房租|还信用卡|还花呗|续订|取消订阅|退订|买票|付尾款|兑奖|领奖|拉会|腾讯会议|飞书会议|钉钉会议|zoom|teams|例会|站会|晨会|周会|月会|复核|校对|修改一下|改一下|补一下|补交|补录|上传|导出|整理|汇总|统计|排查|测一下|跑一下|发邮件|回邮件|回消息|回微信|回QQ|打个电话|拨打|约谈|跟进|催一下|反馈|同步给|抄送|盖章|归档|封版|切流|压测|演练|值守|交接|交报告|交论文|查重|退课|补考|缓考|四六级|考研|考公|教资|报名表|签到表|点名|测验|小测|实验课|班会|组会|还房贷|还车贷|交水电|交电费|交网费|交话费|充话费|交物业|交社保|交医保|报税|个税|退税|年检|保养|换证|续签|签证|护照|办卡|领证|拿药|吃药|复诊|拆线|打疫苗|理发|洗车|寄快递|发快递|退货|换货|七天无理由|确认收货|评价返现|赶高铁|赶飞机|检票|安检|退房|入住|订酒店|订机票|订车票|抢车票|候补|接娃|接孩子|家长会|喂猫|遛狗|浇花|拿外卖|关火|关窗|带伞|带证件|带身份证|带电脑|带充电器|带合同|别忘记|别忘了|别忘|千万别忘|记得|提醒我|提醒一下|注意查收|准时参加|按时提交|麻烦.{0,12}(?:发|交|改|填|传|给|看|核|对|查|处理|确认|安排)|请(?:大家|你|各位|于).{0,14}(?:参加|提交|完成|发送|填写|准备|准时|处理|确认|核对))",
        )
        .unwrap()
    })
}

fn re_fuzzy_time_cue() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(等下|等一下|等会儿?|待会儿?|一会儿?|稍后|过会儿?|过一下|回头|晚点|晚一点|忙完|马上)")
            .unwrap()
    })
}

fn re_fuzzy_todo_action_kw() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)(开会|会议|评审|拉会|腾讯会议|飞书会议|钉钉会议|zoom|teams|拿东西|取东西|拿快递|取快递|拿外卖|寄快递|发邮件|回邮件|回消息|回微信|回QQ|回电话|回电|联系|提交|上交|交报告|交作业|核对|看一下|看下|买东西|买菜|吃药|出门|出发|接人|打卡|报销|关火|汇报|演示|上线|部署)",
        )
        .unwrap()
    })
}

fn re_fuzzy_negation() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(不用|不必|别去|算了|取消|改天再说|再说吧|凉了|黄了)").unwrap())
}

fn re_past_tense_marker() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(昨天|前天|上周|上个月|去年|刚才|刚刚|已经完成|已完成|已提交|已结束|已过期|开完会|交完了|发布于|发表于|更新于|编辑于|投稿于|上映于|创建于|此前|当年|曾于|分钟前|小时前|天前|年前|已正式发布|已经发布|成功证明)",
        )
        .unwrap()
    })
}

fn re_code_prefix() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?m)^\s*(import |export |fn |pub fn |impl |struct |enum |def |class |SELECT |INSERT |UPDATE |DELETE |const |let |var |function |package |use [a-z_]+::)",
        )
        .unwrap()
    })
}

fn clean_extracted_url(raw: &str) -> String {
    let trimmed = raw.trim_end_matches(|c: char| {
        matches!(
            c,
            '.' | ',' | ';' | ':' | '!' | '?' | ')' | ']' | '}' | '"' | '\'' | '」' | '】' | '。' | '，' | '；' | '：' | '！' | '？'
        )
    });
    crate::models::sanitize_tracking_url(trimmed)
}

/// 从文本（例如视频简介/置顶评论）中提取明确的电商或官方商店直链（用于优先降级为免费 UrlFetch）
pub fn extract_direct_commerce_url(text: &str) -> Option<String> {
    for m in re_any_url().find_iter(text) {
        let clean = clean_extracted_url(m.as_str());
        if !is_passive_media_or_news_url(&clean) && re_commerce_release_url().is_match(&clean) {
            return Some(clean);
        }
    }
    None
}

fn line_looks_like_code(line: &str) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return false;
    }
    if re_code_prefix().is_match(trimmed) {
        return true;
    }
    let code_punct = trimmed
        .chars()
        .filter(|c| matches!(c, '{' | '}' | ';'))
        .count();
    code_punct >= 3 || trimmed.contains("=>") || trimmed.contains("->")
}

fn looks_like_code_snippet(text: &str) -> bool {
    if re_code_prefix().is_match(text) {
        return true;
    }
    let lines = text.lines().count();
    let code_punct = text
        .chars()
        .filter(|c| matches!(c, '{' | '}' | ';'))
        .count();
    let arrows = text.matches("=>").count() + text.matches("->").count();
    (lines >= 2 && code_punct >= 4) || (lines >= 2 && arrows >= 2)
}

fn match_received_todo_signal(lines: &[&str]) -> Option<String> {
    let non_code: Vec<&str> = lines
        .iter()
        .copied()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !line_looks_like_code(l))
        .collect();

    for idx in 0..non_code.len() {
        let single = non_code[idx];
        if !re_past_tense_marker().is_match(single) && re_todo_time_cue().is_match(single) {
            if let Some(act) = re_todo_action_kw().find(single) {
                return Some(act.as_str().to_string());
            }
        }
        if idx + 1 < non_code.len() {
            let next_line = non_code[idx + 1];
            if re_past_tense_marker().is_match(single)
                || re_past_tense_marker().is_match(next_line)
            {
                continue;
            }
            let pair = format!("{single} {next_line}");
            if re_todo_time_cue().is_match(&pair) {
                if let Some(act) = re_todo_action_kw().find(&pair) {
                    return Some(act.as_str().to_string());
                }
            }
        }
    }
    for single in &non_code {
        if !re_past_tense_marker().is_match(single)
            && !re_fuzzy_negation().is_match(single)
            && re_fuzzy_time_cue().is_match(single)
        {
            if let Some(act) = re_fuzzy_todo_action_kw().find(single) {
                return Some(format!("fuzzy_todo:{}", act.as_str()));
            }
        }
    }
    None
}

fn has_usage_page_signal(url_opt: Option<&str>, text: &str) -> bool {
    let Some(u) = url_opt.map(str::trim).filter(|s| !s.is_empty()) else {
        return false;
    };
    let u_low = u.to_ascii_lowercase();
    let is_usage_url = u_low.contains("/usage")
        || u_low.contains("/limits")
        || u_low.contains("/quota")
        || u_low.contains("aistudio.google.com")
        || u_low.contains("gemini.google.com/usage");
    if !is_usage_url {
        return false;
    }
    static RE_USAGE_CUE: OnceLock<Regex> = OnceLock::new();
    let re = RE_USAGE_CUE.get_or_init(|| {
        Regex::new(r"(?i)(\d{1,2}\s*[:：]\s*\d{2}|\d{1,3}\s*%|重置|刷新|恢复|限额|用量|reset|refresh|limit|quota)").unwrap()
    });
    re.is_match(text)
}

/// 纯本地 0 Token 上下文初筛（支持自定义关注关键词、页面标题/URL 辅助线索与长 OCR 文本截断）
pub fn prefilter_intent_with_extras(
    raw: &str,
    page_title: Option<&str>,
    url: Option<&str>,
    ignored_keywords: &[String],
    extra_keywords: &[String],
    max_chars: usize,
    truncate_long: bool,
) -> Option<ClipboardSignal> {
    let raw_trimmed = raw.trim();
    let capped = max_chars.max(128);
    let len = raw_trimmed.chars().count();
    if !truncate_long && (len < 8 || len > capped) {
        return None;
    }

    let trimmed_owned: String;
    let trimmed: &str = if truncate_long && len > capped {
        let head_n = capped / 2;
        let tail_n = capped - head_n;
        let head: String = raw_trimmed.chars().take(head_n).collect();
        let tail_chars: Vec<char> = raw_trimmed.chars().skip(len.saturating_sub(tail_n)).collect();
        let tail: String = tail_chars.into_iter().collect();
        trimmed_owned = format!("{head}\n{tail}");
        &trimmed_owned
    } else {
        raw_trimmed
    };

    let clean_title = page_title.map(str::trim).filter(|s| !s.is_empty());
    let search_owned;
    let search_text: &str = match clean_title {
        Some(t) if !trimmed.is_empty() => {
            search_owned = format!("{t}\n{trimmed}");
            &search_owned
        }
        Some(t) => t,
        None => trimmed,
    };
    if search_text.chars().count() < 8 {
        return None;
    }

    let lower = search_text.to_lowercase();
    for kw in ignored_keywords {
        let needle = kw.trim().to_lowercase();
        if !needle.is_empty() && lower.contains(&needle) {
            return None;
        }
    }

    if re_sensitive_token().is_match(search_text) {
        return None;
    }

    let lines: Vec<&str> = trimmed.lines().collect();
    let non_code_body: String = lines
        .iter()
        .copied()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !line_looks_like_code(l))
        .collect::<Vec<_>>()
        .join("\n");
    let non_code_search = match clean_title {
        Some(t) if !non_code_body.is_empty() => format!("{t}\n{non_code_body}"),
        Some(t) => t.to_string(),
        None => non_code_body,
    };

    // 过滤浏览器导航拼接行、播放器进度条及历史元数据行后，用于后续弱意图/待办/时间初筛
    let clean_non_code_lines: Vec<&str> = lines
        .iter()
        .copied()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !line_looks_like_code(l) && !is_ui_chrome_or_metadata_line(l))
        .collect();
    let clean_non_code_body = clean_non_code_lines.join("\n");
    let clean_non_code_search = match clean_title {
        Some(t) if !clean_non_code_body.is_empty() => format!("{t}\n{clean_non_code_body}"),
        Some(t) => t.to_string(),
        None => clean_non_code_body,
    };

    let url_in_text = re_any_url()
        .find(trimmed)
        .map(|m| clean_extracted_url(m.as_str()));
    let effective_url = url
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or(url_in_text);

    // 优先在非代码行与标题/URL 上匹配 AI 额度/配额刷新（防止 IDE 或侧栏代码片段干扰误杀）
    if !non_code_search.is_empty() {
        if let Some(quota_hit) = re_quota_refresh_kw().find(&non_code_search) {
            return Some(ClipboardSignal {
                text: trimmed.to_string(),
                url: effective_url,
                matched_reason: format!(
                    "quota_refresh:{}",
                    quota_hit.as_str().chars().take(20).collect::<String>()
                ),
            });
        }
        if has_usage_page_signal(effective_url.as_deref(), &non_code_search) {
            return Some(ClipboardSignal {
                text: trimmed.to_string(),
                url: effective_url,
                matched_reason: "quota_refresh:usage_url".to_string(),
            });
        }
    }

    if looks_like_code_snippet(trimmed) {
        return None;
    }

    for extra in extra_keywords {
        let trimmed_extra = extra.trim();
        let needle = trimmed_extra.to_lowercase();
        if !needle.is_empty() && lower.contains(&needle) {
            return Some(ClipboardSignal {
                text: trimmed.to_string(),
                url: effective_url,
                matched_reason: format!(
                    "extra_kw:{}",
                    trimmed_extra.chars().take(20).collect::<String>()
                ),
            });
        }
    }

    if crate::passive_rules::is_low_signal_browse_or_search_url(effective_url.as_deref()) {
        return None;
    }

    // 屏幕无感 OCR 在视频/图文资讯页不直接一刀切拒绝：改为在去噪及排除过去态行后，匹配明确的数码新品/发售/降价/抢购信号
    if truncate_long
        && effective_url
            .as_deref()
            .map(is_passive_media_or_news_url)
            .unwrap_or(false)
    {
        let fresh_body: String = clean_non_code_lines
            .iter()
            .copied()
            .filter(|l| !re_past_tense_marker().is_match(l))
            .collect::<Vec<_>>()
            .join("\n");
        let fresh_search = match clean_title.filter(|t| !re_past_tense_marker().is_match(t)) {
            Some(t) if !fresh_body.is_empty() => format!("{t}\n{fresh_body}"),
            Some(t) => t.to_string(),
            None => fresh_body,
        };
        if crate::passive_rules::is_finance_or_politics_news_context(&fresh_search)
            && extract_direct_commerce_url(trimmed).is_none()
        {
            return None;
        }
        if let Some(kw_hit) = re_media_product_intent_kw().find(&fresh_search) {
            return Some(ClipboardSignal {
                text: trimmed.to_string(),
                url: effective_url,
                matched_reason: format!(
                    "media_product:{}",
                    kw_hit.as_str().chars().take(20).collect::<String>()
                ),
            });
        }
        if let Some(time_hit) = re_media_release_time_cue().find(&fresh_search) {
            return Some(ClipboardSignal {
                text: trimmed.to_string(),
                url: effective_url,
                matched_reason: format!(
                    "media_time:{}",
                    time_hit.as_str().chars().take(16).collect::<String>()
                ),
            });
        }
        return None;
    }

    if !clean_non_code_search.is_empty() {
        if let Some(kw_hit) = re_weak_intent_kw().find(&clean_non_code_search) {
            return Some(ClipboardSignal {
                text: trimmed.to_string(),
                url: effective_url,
                matched_reason: format!("weak_kw:{}", kw_hit.as_str()),
            });
        }

        let search_lines: Vec<&str> = clean_non_code_search.lines().collect();
        if let Some(todo_kw) = match_received_todo_signal(&search_lines) {
            let matched_reason = if todo_kw.starts_with("fuzzy_todo:") {
                todo_kw
            } else {
                format!("received_todo:{todo_kw}")
            };
            return Some(ClipboardSignal {
                text: trimmed.to_string(),
                url: effective_url,
                matched_reason,
            });
        }

        if let Some(time_hit) = re_explicit_time_cue().find(&clean_non_code_search) {
            return Some(ClipboardSignal {
                text: trimmed.to_string(),
                url: effective_url,
                matched_reason: format!(
                    "time_event:{}",
                    time_hit.as_str().chars().take(16).collect::<String>()
                ),
            });
        }
    }

    let is_media_url = effective_url
        .as_deref()
        .map(is_passive_media_or_news_url)
        .unwrap_or(false);
    static RE_COMMERCE_CUE: OnceLock<Regex> = OnceLock::new();
    let has_commerce_cue = RE_COMMERCE_CUE
        .get_or_init(|| {
            Regex::new(
                r"(?i)(补货|缺货|降价|预售|预约|暂未上市|即将发售|到货通知|开售|开抢|放票|抢购|秒杀|coming soon|out of stock|pre-order|preorder)",
            )
            .unwrap()
        })
        .is_match(&clean_non_code_search);
    if !is_media_url && has_commerce_cue {
        if let Some(url_hit) = re_commerce_release_url().find(trimmed) {
            let clean = clean_extracted_url(url_hit.as_str());
            if !is_passive_media_or_news_url(&clean) {
                return Some(ClipboardSignal {
                    text: trimmed.to_string(),
                    url: effective_url.or(Some(clean)),
                    matched_reason: "commerce_or_release_url".to_string(),
                });
            }
        }
        if let Some(u) = effective_url.as_deref() {
            if re_commerce_release_url().is_match(u) {
                return Some(ClipboardSignal {
                    text: trimmed.to_string(),
                    url: effective_url,
                    matched_reason: "commerce_or_release_url".to_string(),
                });
            }
        }
    }

    None
}

/// 纯本地 0 Token 上下文初筛（向下兼容封装）
#[allow(dead_code)]
pub fn prefilter_intent_context(
    raw: &str,
    page_title: Option<&str>,
    url: Option<&str>,
    ignored_keywords: &[String],
    max_chars: usize,
    truncate_long: bool,
) -> Option<ClipboardSignal> {
    prefilter_intent_with_extras(
        raw,
        page_title,
        url,
        ignored_keywords,
        &[],
        max_chars,
        truncate_long,
    )
}

/// 纯本地 0 Token 初筛：95%+ 普通文本、短文本、代码与敏感信息在本地直接丢弃
#[allow(dead_code)]
pub fn prefilter_intent_text(
    raw: &str,
    ignored_keywords: &[String],
    max_chars: usize,
) -> Option<ClipboardSignal> {
    prefilter_intent_context(raw, None, None, ignored_keywords, max_chars, false)
}

/// 剪贴板专用 0 Token 初筛（兼容原有调用与字数上限）
#[allow(dead_code)]
pub fn prefilter_clipboard_text(
    raw: &str,
    ignored_keywords: &[String],
) -> Option<ClipboardSignal> {
    prefilter_intent_text(raw, ignored_keywords, 1500)
}

/// 采样计算 BGRA 图像的 64 位 FNV-1a 轻量指纹（32x32 网格，用于剪贴板图片高速去重）
pub fn sample_bgra_hash(width: u32, height: u32, bgra: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    if width == 0 || height == 0 || bgra.len() < (width as usize) * (height as usize) * 4 {
        return hash;
    }
    let step_x = (width / 32).max(1);
    let step_y = (height / 32).max(1);
    let mut y = 0u32;
    while y < height {
        let row_base = (y as usize) * (width as usize) * 4;
        let mut x = 0u32;
        while x < width {
            let idx = row_base + (x as usize) * 4;
            for c in &bgra[idx..idx + 3] {
                hash ^= u64::from(*c);
                hash = hash.wrapping_mul(0x0100_0000_01b3);
            }
            x += step_x;
        }
        y += step_y;
    }
    hash ^= u64::from(width) << 32 | u64::from(height);
    hash
}

/// 纯函数解码 Windows 剪贴板 `CF_DIB` 字节流为 Top-Down BGRA8 缓冲，超大截图按比例下采样至 `max_dim`
pub fn decode_cf_dib_to_bgra(
    dib_bytes: &[u8],
    max_dim: u32,
) -> Option<(u32, u32, Vec<u8>, u64)> {
    if dib_bytes.len() < 40 {
        return None;
    }
    let read_u16 = |off: usize| -> Option<u16> {
        let b: [u8; 2] = dib_bytes.get(off..off + 2)?.try_into().ok()?;
        Some(u16::from_le_bytes(b))
    };
    let read_u32 = |off: usize| -> Option<u32> {
        let b: [u8; 4] = dib_bytes.get(off..off + 4)?.try_into().ok()?;
        Some(u32::from_le_bytes(b))
    };
    let read_i32 = |off: usize| -> Option<i32> {
        let b: [u8; 4] = dib_bytes.get(off..off + 4)?.try_into().ok()?;
        Some(i32::from_le_bytes(b))
    };

    let bi_size = read_u32(0)?;
    if bi_size < 40 || (bi_size as usize) > dib_bytes.len() {
        return None;
    }
    let raw_w = read_i32(4)?;
    let raw_h = read_i32(8)?;
    let bi_planes = read_u16(12)?;
    let bi_bit_count = read_u16(14)?;
    let bi_compression = read_u32(16)?;
    let bi_clr_used = read_u32(32)?;

    if raw_w < 16 || raw_w > 8192 || bi_planes != 1 {
        return None;
    }
    let abs_h = raw_h.checked_abs()?;
    if abs_h < 16 || abs_h > 8192 {
        return None;
    }
    if !matches!(bi_bit_count, 24 | 32) {
        return None;
    }
    // 仅支持 BI_RGB (0) 与 BI_BITFIELDS (3)
    if !matches!(bi_compression, 0 | 3) {
        return None;
    }

    let src_w = raw_w as usize;
    let src_h = abs_h as usize;
    let bottom_up = raw_h > 0;
    let bpp = usize::from(bi_bit_count / 8);

    // BI_BITFIELDS (3) 且头部为标准 BITMAPINFOHEADER (40B) 时紧跟 12 字节 RGB 掩码
    let bitfield_extra = if bi_compression == 3 && bi_size == 40 {
        12usize
    } else {
        0
    };
    let palette_extra = usize::try_from(bi_clr_used).ok()?.checked_mul(4)?;
    let header_offset = usize::try_from(bi_size)
        .ok()?
        .checked_add(bitfield_extra)?
        .checked_add(palette_extra)?;

    let row_bytes = src_w.checked_mul(bpp)?;
    let src_stride = (row_bytes.checked_add(3)?) & !3;
    let total_pixel_bytes = src_stride.checked_mul(src_h)?;
    let required_len = header_offset.checked_add(total_pixel_bytes)?;
    if dib_bytes.len() < required_len {
        return None;
    }

    // 探测 32-bit BI_BITFIELDS 是否为少见的 RGBA (R=0xFF, B=0xFF0000) 顺序，默认 BGRA
    let swap_rb_32 = if bi_bit_count == 32 && bi_compression == 3 && dib_bytes.len() >= 52 {
        let mask_off = 40usize;
        let r_mask = read_u32(mask_off).unwrap_or(0x00FF_0000);
        let b_mask = read_u32(mask_off + 8).unwrap_or(0x0000_00FF);
        r_mask == 0x0000_00FF && b_mask == 0x00FF_0000
    } else {
        false
    };

    let pixels = &dib_bytes[header_offset..required_len];
    let clamped_max = max_dim.clamp(256, 4096) as usize;
    let longest = src_w.max(src_h);
    let (dst_w, dst_h) = if longest > clamped_max {
        (
            ((src_w * clamped_max) / longest).max(16),
            ((src_h * clamped_max) / longest).max(16),
        )
    } else {
        (src_w, src_h)
    };

    let out_len = dst_w.checked_mul(dst_h)?.checked_mul(4)?;
    let mut out = vec![0u8; out_len];

    for dy in 0..dst_h {
        let sy = if dst_h == src_h {
            dy
        } else {
            (dy * src_h) / dst_h
        };
        let src_row_idx = if bottom_up { src_h - 1 - sy } else { sy };
        let src_row = &pixels[src_row_idx * src_stride..(src_row_idx + 1) * src_stride];
        let dst_row = &mut out[dy * dst_w * 4..(dy + 1) * dst_w * 4];

        for dx in 0..dst_w {
            let sx = if dst_w == src_w {
                dx
            } else {
                (dx * src_w) / dst_w
            };
            let s_off = sx * bpp;
            let d_off = dx * 4;
            if bpp == 3 {
                dst_row[d_off] = src_row[s_off];
                dst_row[d_off + 1] = src_row[s_off + 1];
                dst_row[d_off + 2] = src_row[s_off + 2];
                dst_row[d_off + 3] = 255;
            } else if swap_rb_32 {
                dst_row[d_off] = src_row[s_off + 2];
                dst_row[d_off + 1] = src_row[s_off + 1];
                dst_row[d_off + 2] = src_row[s_off];
                dst_row[d_off + 3] = 255;
            } else {
                dst_row[d_off] = src_row[s_off];
                dst_row[d_off + 1] = src_row[s_off + 1];
                dst_row[d_off + 2] = src_row[s_off + 2];
                dst_row[d_off + 3] = 255;
            }
        }
    }

    let hash = sample_bgra_hash(dst_w as u32, dst_h as u32, &out);
    Some((dst_w as u32, dst_h as u32, out, hash))
}

#[cfg(windows)]
mod win_clip {
    use super::decode_cf_dib_to_bgra;
    use windows_sys::Win32::Foundation::HGLOBAL;
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, GetClipboardData, GetClipboardSequenceNumber, IsClipboardFormatAvailable,
        OpenClipboard,
    };
    use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};

    const CF_DIB: u32 = 8;
    const CF_UNICODETEXT: u32 = 13;
    const MAX_CLIPBOARD_DIB_BYTES: usize = 64 * 1024 * 1024;

    pub fn sequence_number() -> u32 {
        unsafe { GetClipboardSequenceNumber() }
    }

    struct ClipboardGuard;
    impl Drop for ClipboardGuard {
        fn drop(&mut self) {
            unsafe {
                CloseClipboard();
            }
        }
    }

    pub fn read_unicode_text() -> Option<String> {
        unsafe {
            if IsClipboardFormatAvailable(CF_UNICODETEXT) == 0 {
                return None;
            }
            if OpenClipboard(std::ptr::null_mut()) == 0 {
                return None;
            }
            let _guard = ClipboardGuard;
            let handle = GetClipboardData(CF_UNICODETEXT);
            if handle.is_null() {
                return None;
            }
            let hglobal = handle as HGLOBAL;
            let ptr = GlobalLock(hglobal) as *const u16;
            if ptr.is_null() {
                return None;
            }
            let byte_size = GlobalSize(hglobal);
            let max_u16 = (byte_size / 2).min(32_768);
            let slice = std::slice::from_raw_parts(ptr, max_u16);
            let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
            let result = String::from_utf16_lossy(&slice[..end]);
            GlobalUnlock(hglobal);
            Some(result)
        }
    }

    pub fn read_dib_bgra(max_dim: u32) -> Option<(u32, u32, Vec<u8>, u64)> {
        unsafe {
            if IsClipboardFormatAvailable(CF_DIB) == 0 {
                return None;
            }
            if OpenClipboard(std::ptr::null_mut()) == 0 {
                return None;
            }
            let _guard = ClipboardGuard;
            let handle = GetClipboardData(CF_DIB);
            if handle.is_null() {
                return None;
            }
            let hglobal = handle as HGLOBAL;
            let byte_size = GlobalSize(hglobal);
            if byte_size < 40 || byte_size > MAX_CLIPBOARD_DIB_BYTES {
                return None;
            }
            let ptr = GlobalLock(hglobal) as *const u8;
            if ptr.is_null() {
                return None;
            }
            let raw = std::slice::from_raw_parts(ptr, byte_size);
            let decoded = decode_cf_dib_to_bgra(raw, max_dim);
            GlobalUnlock(hglobal);
            decoded
        }
    }
}

#[cfg(not(windows))]
mod win_clip {
    pub fn sequence_number() -> u32 {
        0
    }
    pub fn read_unicode_text() -> Option<String> {
        None
    }
    pub fn read_dib_bgra(_max_dim: u32) -> Option<(u32, u32, Vec<u8>, u64)> {
        None
    }
}

/// 读取当前系统剪贴板中的 `CF_DIB` 位图并转换为 Top-Down BGRA8（非图片或无可用内容返回 `None`）
pub fn read_clipboard_dib_bgra(max_dim: u32) -> Option<(u32, u32, Vec<u8>, u64)> {
    win_clip::read_dib_bgra(max_dim)
}

type ClipboardPollSnapshot = (
    crate::config::SensorsConfig,
    bool,
    crate::config::LlmConfig,
    crate::config::FatigueConfig,
    u32,
);

fn read_clipboard_cfg(app: &AppHandle) -> Option<ClipboardPollSnapshot> {
    let state = app.state::<crate::AppState>();
    let cfg = state.config.read().ok()?;
    Some((
        cfg.sensors.clone(),
        cfg.fatigue.dnd_mode,
        cfg.llm.clone(),
        cfg.fatigue.clone(),
        cfg.watcher.default_check_interval_hours,
    ))
}

/// 启动零感剪贴板哨兵：无变动不打开剪贴板；支持文本与截图/海报图片离线 OCR，95%+ 内容本地 0 Token 丢弃
pub fn spawn_clipboard_sensor(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let mut last_seq = win_clip::sequence_number();
        let mut last_text_hash = String::new();
        let mut last_image_hash: Option<u64> = None;

        loop {
            let Some((sensors_cfg, dnd_mode, llm_cfg, fatigue_cfg, default_interval_h)) =
                read_clipboard_cfg(&app)
            else {
                tokio::time::sleep(Duration::from_millis(1500)).await;
                continue;
            };

            let poll_ms = sensors_cfg.clipboard_poll_ms.clamp(500, 60_000);
            tokio::time::sleep(Duration::from_millis(poll_ms)).await;

            let seq = win_clip::sequence_number();
            if seq == last_seq {
                continue;
            }
            last_seq = seq;

            if !sensors_cfg.clipboard_enabled || dnd_mode {
                continue;
            }

            let mut is_image_ocr = false;
            let clip_text = if let Some(txt) = win_clip::read_unicode_text() {
                let content_hash = sha256_hex(txt.trim());
                if content_hash == last_text_hash {
                    continue;
                }
                last_text_hash = content_hash;
                txt
            } else if sensors_cfg.clipboard_image_ocr {
                let Ok(Some((w, h, bgra, img_hash))) =
                    tokio::task::spawn_blocking(|| win_clip::read_dib_bgra(1920)).await
                else {
                    continue;
                };
                if last_image_hash == Some(img_hash) {
                    continue;
                }
                last_image_hash = Some(img_hash);

                let Ok(Ok(ocr_txt)) = tokio::task::spawn_blocking(move || {
                    crate::sensors::ocr::ocr_bgra_buffer(w, h, &bgra)
                })
                .await
                else {
                    continue;
                };
                let trimmed_ocr = ocr_txt.trim().to_string();
                if trimmed_ocr.is_empty() {
                    continue;
                }
                is_image_ocr = true;
                trimmed_ocr
            } else {
                continue;
            };

            let (max_chars, truncate_long) = if is_image_ocr {
                (4000usize, true)
            } else {
                (1500usize, false)
            };

            let Some(signal) = prefilter_intent_with_extras(
                &clip_text,
                if is_image_ocr {
                    Some("剪贴板图片 OCR")
                } else {
                    None
                },
                None,
                &sensors_cfg.ignored_keywords,
                &sensors_cfg.screen_extra_keywords,
                max_chars,
                truncate_long,
            ) else {
                continue;
            };

            let now = Local::now().fixed_offset();
            let pre_fp = compute_task_fingerprint(&signal.text, signal.url.as_deref());
            let fatigue_engine = {
                let state = app.state::<crate::AppState>();
                if state
                    .fatigue
                    .check_can_suggest(
                        &fatigue_cfg,
                        TaskSource::PassiveClipboard,
                        signal.url.as_deref(),
                        &pre_fp,
                        now,
                    )
                    .is_err()
                {
                    continue;
                }
                state.fatigue.clone()
            };

            match crate::llm::evaluate_passive_intent_guarded(
                &llm_cfg,
                &sensors_cfg,
                &fatigue_engine,
                TaskSource::PassiveClipboard,
                &signal.text,
                signal.url.as_deref(),
                if is_image_ocr {
                    Some("剪贴板图片 OCR")
                } else {
                    None
                },
                default_interval_h,
                sensors_cfg.screen_lead_minutes,
                now,
                false,
            )
            .await
            {
                Ok(outcome) if outcome.worth_watching => {
                    if let Some(mut task) = outcome.task {
                        if is_image_ocr {
                            if let Some(prov) = task.provenance.as_mut() {
                                if prov.app_or_window.is_none() {
                                    prov.app_or_window = Some("剪贴板图片 OCR".to_string());
                                }
                                if prov.matched_snippet.is_none() {
                                    prov.matched_snippet =
                                        crate::models::clip_snippet(&clip_text, 140);
                                }
                            }
                        }
                        let _ = crate::ingest_server::submit_candidate_from_app_with_opts(
                            &app,
                            task,
                            outcome.reason.clone(),
                            outcome.force_pending_confirm,
                        );
                        for mut extra_t in outcome.extra_tasks {
                            if is_image_ocr {
                                if let Some(prov) = extra_t.provenance.as_mut() {
                                    if prov.app_or_window.is_none() {
                                        prov.app_or_window = Some("剪贴板图片 OCR".to_string());
                                    }
                                    if prov.matched_snippet.is_none() {
                                        prov.matched_snippet =
                                            crate::models::clip_snippet(&clip_text, 140);
                                    }
                                }
                            }
                            let extra_reason = extra_t
                                .suggest_reason
                                .clone()
                                .unwrap_or_else(|| outcome.reason.clone());
                            let _ = crate::ingest_server::submit_candidate_from_app_with_opts(
                                &app,
                                extra_t,
                                extra_reason,
                                outcome.force_pending_confirm,
                            );
                        }
                    }
                }
                Ok(_) => {}
                Err(e) => {
                    eprintln!("[clipboard] 意图评估失败（已静默忽略）: {e}");
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefilter_drops_noise_code_and_secrets_at_zero_token() {
        let ignored = vec![
            "password".to_string(),
            "BEGIN PRIVATE KEY".to_string(),
            "sk-".to_string(),
        ];

        assert!(prefilter_clipboard_text("短文本", &ignored).is_none());
        assert!(prefilter_clipboard_text("my password is 123456789", &ignored).is_none());
        assert!(prefilter_clipboard_text(
            "sk-proj-abcdefghijklmnopqrstuvwxyz123456 暂未上市",
            &ignored
        )
        .is_none());
        assert!(prefilter_clipboard_text(
            "fn main() {\n  let x = 1;\n  let y = 2;\n  println!(\"{x}\");\n}",
            &ignored
        )
        .is_none());
        assert!(prefilter_clipboard_text("今天中午去吃牛肉面还是盖浇饭？", &ignored).is_none());
    }

    #[test]
    fn prefilter_accepts_weak_intent_text_and_commerce_urls() {
        let ignored = vec!["password".to_string(), "sk-".to_string()];

        let hit1 = prefilter_clipboard_text(
            "某款旗舰新机暂未上市，敬请期待下周发布会价格公布",
            &ignored,
        )
        .expect("弱意图关键词应命中");
        assert!(hit1.matched_reason.starts_with("weak_kw:"));
        assert!(hit1.url.is_none());

        let hit2 = prefilter_clipboard_text(
            "快看看这个新品页面 https://item.jd.com/1000998877.html，好像快补货了",
            &ignored,
        )
        .expect("主流电商商品链接应命中");
        assert_eq!(hit2.url.as_deref(), Some("https://item.jd.com/1000998877.html"));

        let hit3 = prefilter_intent_text(
            "哔哩哔哩活动预告：11月25日 20:00 限时福利抢购大额优惠券",
            &ignored,
            4000,
        )
        .expect("活动优惠时间语义应命中");
        assert!(hit3.matched_reason.starts_with("weak_kw:") || hit3.matched_reason.starts_with("time_event:"));

        let hit4 = prefilter_intent_text(
            "QQ 群转发：每天记得来这里每日签到领会员红包",
            &ignored,
            4000,
        )
        .expect("签到提醒关键词应命中");
        assert!(hit4.matched_reason.starts_with("weak_kw:"));
    }

    #[test]
    fn prefilter_accepts_quota_refresh_and_received_todos_while_dropping_past_tense() {
        let ignored = vec!["password".to_string(), "sk-".to_string()];

        // 1. Gemini 用量管理（含中英文及 IDE 代码窗口叠加场景）
        let q1 = prefilter_intent_text(
            "Gemini Pro 用量管理\n已使用 100%，5小时后刷新",
            &ignored,
            4000,
        )
        .expect("中文额度刷新应命中");
        assert!(q1.matched_reason.starts_with("quota_refresh:"));

        let q2 = prefilter_intent_text(
            "fn main() {\n  let x = 1;\n  let y = 2;\n  println!(\"{x}\");\n}\nGemini Usage\nResets in 4h 30m",
            &ignored,
            4000,
        )
        .expect("IDE 背景叠加用量弹窗不应被代码过滤误杀");
        assert!(q2.matched_reason.starts_with("quota_refresh:"));

        // 2. 聊天收到待办消息（时间 + 动作双因子）
        let t1 = prefilter_intent_text(
            "张三: 明天下午3点半开需求评审会，别忘了带上文档",
            &ignored,
            4000,
        )
        .expect("明确会议待办应命中");
        assert!(t1.matched_reason.starts_with("received_todo:"));

        let t2 = prefilter_intent_text(
            "主管：今晚8点前把报销单发给我",
            &ignored,
            4000,
        )
        .expect("明确提交待办应命中");
        assert!(t2.matched_reason.starts_with("received_todo:"));

        // 3. 过去态或无明确动作的日常闲聊应被 0 Token 丢弃
        assert!(
            prefilter_intent_text("张三: 昨天下午3点已经开完会了，辛苦大家", &ignored, 4000)
                .is_none(),
            "过去态会议记录不应触发待办提醒"
        );
        assert!(
            prefilter_intent_text("今天中午下楼散步顺便买了杯奶茶", &ignored, 4000).is_none(),
            "日常闲聊无动作关键词不应命中"
        );
    }

    #[test]
    fn prefilter_accepts_gemini_real_usage_page_and_colloquial_todos() {
        let ignored = vec!["password".to_string(), "sk-".to_string()];

        // 1. 真实 Gemini 用量限额页（即使无 "5小时后刷新" 字样，仅含 用量限额/重置时间）
        let real_gemini = "Gemini\n用量限额 PRO\n当前用量 已使用 92%\n重置时间：19:01\n每周限额 已使用 93%\n重置时间：11月23日11:01";
        let g1 = prefilter_intent_context(
            real_gemini,
            Some("用量 - Google Chrome"),
            Some("https://gemini.google.com/usage"),
            &ignored,
            6000,
            true,
        )
        .expect("真实 Gemini 用量限额页面应命中初筛");
        assert!(g1.matched_reason.starts_with("quota_refresh:"), "{g1:?}");

        // 2. 长 OCR 文本超出 max_chars 在 truncate_long=true 时应截断保留而非丢弃
        let long_ocr = format!("{}\n用量限额\n当前用量 已使用 92%\n重置时间：19:01", "闲聊历史标题\n".repeat(30));
        let g2 = prefilter_intent_context(
            &long_ocr,
            Some("用量 - Google Chrome"),
            Some("https://gemini.google.com/usage"),
            &ignored,
            180,
            true,
        )
        .expect("超长 OCR 文本在 truncate_long=true 下应结合 URL/标题通过初筛");
        assert!(g2.matched_reason.starts_with("quota_refresh:"), "{g2:?}");

        // 3. 中文口语待办 + 中文数字时钟
        let t1 = prefilter_intent_context(
            "同事：下午三点半帮我看一下上线方案",
            Some("微信"),
            None,
            &ignored,
            6000,
            true,
        )
        .expect("中文数字时钟 + 口语动词应命中初筛");
        assert!(t1.matched_reason.starts_with("received_todo:"), "{t1:?}");

        let t2 = prefilter_intent_context(
            "老师：半小时后交作业别忘记了",
            Some("QQ"),
            None,
            &ignored,
            6000,
            true,
        )
        .expect("半小时后交作业应命中初筛");
        assert!(t2.matched_reason.starts_with("received_todo:"), "{t2:?}");
    }

    #[test]
    fn prefilter_expanded_keywords_and_extra_keywords_hit_zero_token() {
        let ignored = vec!["password".to_string(), "sk-".to_string()];
        let extras = vec!["RTX 5090".to_string(), "开放公测".to_string()];

        // 1. 电商/大促/新品/游戏/票务/生活扩充关键词
        for sample in [
            "618 超级秒杀抄底直降，前1000名免息分期",
            "星穹铁道前瞻特别节目明日开启，直播间发放兑换码与福利码",
            "演唱会明日 20:00 正式放票，注意选座与二开回流票",
            "周五 10:00 腾讯会议同步一下压测与封版进度",
            "月底前记得交房租并完成个人所得税退税申报",
            "你的每日免费生图次数已用完，将在 3小时后恢复次数",
        ] {
            assert!(
                prefilter_intent_with_extras(sample, None, None, &ignored, &extras, 4000, true)
                    .is_some(),
                "扩充本地关键词应命中: {sample}"
            );
        }

        // 2. 用户自定义高优关键词优先命中，但仍受密码/私钥敏感过滤保护
        let custom_hit = prefilter_intent_with_extras(
            "群友消息：某渠道 RTX 5090 晚上可能有动静",
            Some("QQ"),
            None,
            &ignored,
            &extras,
            4000,
            true,
        )
        .expect("自定义高优关键词应命中");
        assert!(custom_hit.matched_reason.starts_with("extra_kw:"), "{custom_hit:?}");

        assert!(
            prefilter_intent_with_extras(
                "password=123 RTX 5090",
                None,
                None,
                &ignored,
                &extras,
                4000,
                true,
            )
            .is_none(),
            "自定义关键词绝不能绕过敏感词过滤"
        );
        assert!(
            prefilter_intent_with_extras(
                "今天天气真不错，等会儿去散步吧",
                None,
                None,
                &ignored,
                &extras,
                4000,
                true,
            )
            .is_none(),
            "日常闲聊依然应被 0 Token 拦截"
        );
    }

    #[test]
    fn prefilter_blocks_bilibili_video_news_chrome_and_version_noise() {
        let ignored = vec!["password".to_string(), "sk-".to_string()];
        let extras = vec!["Claude 4".to_string()];

        // 1. 复现用户真实误报现场：B站普通视频播放页（含投稿时间/导航栏/版本号/评论）应返回 None
        let bili_video_ocr = "首页 番剧 直播 游戏中心 会员购 漫画 赛事\n\
            【科技补全129】Claude成功证明黎曼猜想；百度连续上线多款工具\n\
            12.3万播放 2026-03-08 发布于上海 未经作者授权，禁止转载\n\
            04:30 / 15:20\n\
            评论区网友：Claude 3.8 真厉害\n\
            3天前";
        assert!(
            prefilter_intent_with_extras(
                bili_video_ocr,
                Some("【科技补全129】Claude成功证明黎曼猜想 - 哔哩哔哩"),
                Some("https://bilibili.com/video/BV1yeyhzxET4/?spm_id_from=333.1365"),
                &ignored,
                &extras,
                6000,
                true,
            )
            .is_none(),
            "B站普通视频播放页不应通过初筛"
        );

        // 2. 即使 URL 缺失，仅凭去噪后的网页导航+元数据+版本号也不应误触发
        assert!(
            prefilter_intent_with_extras(
                bili_video_ocr,
                Some("【科技补全129】Claude成功证明黎曼猜想 - 哔哩哔哩"),
                None,
                &ignored,
                &extras,
                6000,
                true,
            )
            .is_none(),
            "缺失 URL 的普通视频页导航与元数据也不应误触发"
        );

        // 3. B站官方活动页 /blackboard/ 仍正常命中
        assert!(
            prefilter_intent_with_extras(
                "B站周年福利夜 11月25日 20:00 限时抢购优惠券",
                Some("B站活动页面"),
                Some("https://www.bilibili.com/blackboard/era/promo2026"),
                &ignored,
                &extras,
                6000,
                true,
            )
            .is_some(),
            "B站官方活动页应正常命中初筛"
        );

        // 4. 视频页若命中用户明确配置的自定义关键词仍放行
        assert!(
            prefilter_intent_with_extras(
                "视频简介：Claude 4 即将公布评测",
                Some("科技视频"),
                Some("https://bilibili.com/video/BV1xx"),
                &ignored,
                &extras,
                6000,
                true,
            )
            .is_some(),
            "命中用户自定义关注词时应放行"
        );

        // 5. B站数码视频 & 图文资讯含新品未上市/开售/降价信号时应精准放行，日常历史新闻仍拦截
        let bili_hardware = prefilter_intent_with_extras(
            "首页 番剧 直播 动态\n实测参数抢先看，RTX 5070 Ti 暂未上市，预计下月发售",
            Some("【极客湾】RTX 5070 Ti 评测前瞻 - 哔哩哔哩"),
            Some("https://bilibili.com/video/BV1hardware99"),
            &ignored,
            &[],
            6000,
            true,
        )
        .expect("B站数码新品前瞻视频应放行");
        assert!(bili_hardware.matched_reason.starts_with("media_product:"));

        let bili_release = prefilter_intent_with_extras(
            "小米 16 Ultra 深度体验：11月25日 20:00 正式开售，首发价5999",
            Some("小米 16 Ultra 评测 - 哔哩哔哩"),
            Some("https://www.bilibili.com/video/BV1mi16ultra"),
            &ignored,
            &[],
            6000,
            true,
        )
        .expect("B站数码开售评测视频应放行");
        assert!(bili_release.matched_reason.starts_with("media_"));

        let ithome_article = prefilter_intent_with_extras(
            "Switch 2 港版暂未上市，敬请期待正式价格公布",
            Some("任天堂 Switch 2 爆料 - IT之家"),
            Some("https://www.ithome.com/0/800/123.htm"),
            &ignored,
            &[],
            6000,
            true,
        )
        .expect("科技图文爆料应放行");
        assert!(ithome_article.matched_reason.starts_with("media_product:"));

        assert!(
            prefilter_intent_with_extras(
                "苹果 iOS 18.4 已正式发布，带来多项系统流畅度更新\n发布于 2026-03-08",
                Some("iOS 18.4 更新日志 - IT之家"),
                Some("https://www.ithome.com/0/800/456.htm"),
                &ignored,
                &[],
                6000,
                true,
            )
            .is_none(),
            "普通历史更新图文不应误放行"
        );
    }

    #[test]
    fn cf_dib_decoder_supports_24bit_bottom_up_and_32bit_top_down_and_rejects_truncated() {
        // 1. 构造 16x16 24-bit bottom-up DIB（每行 16*3=48 字节，4 字节对齐）
        let w = 16i32;
        let h = 16i32;
        let mut dib24 = Vec::new();
        dib24.extend_from_slice(&40u32.to_le_bytes()); // biSize
        dib24.extend_from_slice(&w.to_le_bytes());
        dib24.extend_from_slice(&h.to_le_bytes());
        dib24.extend_from_slice(&1u16.to_le_bytes()); // biPlanes
        dib24.extend_from_slice(&24u16.to_le_bytes()); // biBitCount
        dib24.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
        dib24.extend_from_slice(&(16u32 * 48).to_le_bytes()); // biSizeImage
        dib24.extend_from_slice(&[0u8; 16]); // pels + clrUsed + clrImportant

        // bottom-up：文件第一行对应图像最底行 y=15（设为红色），文件最后一行对应顶行 y=0（设为蓝色）
        for file_row in 0..16 {
            for _col in 0..16 {
                if file_row == 15 {
                    dib24.extend_from_slice(&[255, 0, 0]); // BGR: 蓝色
                } else {
                    dib24.extend_from_slice(&[0, 0, 255]); // BGR: 红色
                }
            }
        }
        let (dw, dh, bgra24, h24) = decode_cf_dib_to_bgra(&dib24, 1920).expect("24-bit DIB 应解码成功");
        assert_eq!((dw, dh), (16, 16));
        assert_eq!(&bgra24[0..4], &[255, 0, 0, 255], "顶行应映射到底部对齐后的蓝色行");
        assert_eq!(
            &bgra24[15 * 16 * 4..15 * 16 * 4 + 4],
            &[0, 0, 255, 255],
            "底行应映射为红色行且 Alpha=255"
        );
        assert_ne!(h24, 0);

        // 2. 32-bit BI_BITFIELDS top-down（带 12B 掩码，并将图像尺寸按 max_dim=256 测试等比缩放）
        let mut dib32 = Vec::new();
        dib32.extend_from_slice(&40u32.to_le_bytes());
        dib32.extend_from_slice(&32i32.to_le_bytes());
        dib32.extend_from_slice(&(-16i32).to_le_bytes()); // top-down
        dib32.extend_from_slice(&1u16.to_le_bytes());
        dib32.extend_from_slice(&32u16.to_le_bytes());
        dib32.extend_from_slice(&3u32.to_le_bytes()); // BI_BITFIELDS
        dib32.extend_from_slice(&[0u8; 20]);
        // 12 字节 BGRA 掩码：R=0x00FF0000, G=0x0000FF00, B=0x000000FF
        dib32.extend_from_slice(&0x00FF_0000u32.to_le_bytes());
        dib32.extend_from_slice(&0x0000_FF00u32.to_le_bytes());
        dib32.extend_from_slice(&0x0000_00FFu32.to_le_bytes());
        for _ in 0..(32 * 16) {
            dib32.extend_from_slice(&[12, 34, 56, 0]);
        }
        let (dw32, dh32, bgra32, _) = decode_cf_dib_to_bgra(&dib32, 1920).expect("32-bit top-down DIB 应解码成功");
        assert_eq!((dw32, dh32), (32, 16));
        assert_eq!(&bgra32[0..4], &[12, 34, 56, 255]);

        // 3. 截断或过小尺寸应安全返回 None
        assert!(decode_cf_dib_to_bgra(&dib24[..dib24.len() - 10], 1920).is_none());
        assert!(decode_cf_dib_to_bgra(&[0u8; 20], 1920).is_none());

        assert!(is_passive_media_or_news_url("https://live.bilibili.com/1734605793"));
    }
}
