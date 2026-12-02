use regex::Regex;
use std::sync::OnceLock;

pub(crate) fn is_generic_chat_or_app_title(title: &str) -> bool {
    let norm = title.trim().to_ascii_lowercase();
    if norm.is_empty() {
        return true;
    }
    matches!(
        norm.as_str(),
        "qq" | "tim"
            | "微信"
            | "wechat"
            | "weixin"
            | "钉钉"
            | "dingtalk"
            | "飞书"
            | "feishu"
            | "lark"
            | "企业微信"
            | "telegram"
            | "discord"
            | "outlook"
            | "foxmail"
            | "截图粘贴识别"
            | "剪贴板图片 ocr"
            | "胶囊粘贴图片"
    ) || norm.ends_with("聊天记录")
}

pub(crate) fn clean_passive_title(raw_text: &str, page_title: Option<&str>, fallback: &str) -> String {
    let from_title = page_title
        .map(str::trim)
        .map(|s| {
            let mut stripped = s;
            for prefix in ["【新提醒】", "[新提醒]"] {
                if let Some(rest) = stripped.strip_prefix(prefix) {
                    stripped = rest.trim();
                }
            }
            for browser_suffix in [
                " - Google Chrome",
                " - Microsoft Edge",
                " - Mozilla Firefox",
                " - Brave",
                " - Opera",
                " - Vivaldi",
                " - 哔哩哔哩",
                "_哔哩哔哩",
                " - YouTube",
            ] {
                if let Some(pos) = stripped.find(browser_suffix) {
                    stripped = stripped[..pos].trim();
                }
            }
            stripped
        })
        .filter(|s| s.chars().count() >= 4 && !is_generic_chat_or_app_title(s))
        .map(|s| {
            s.split(" - ")
                .next()
                .unwrap_or(s)
                .split('_')
                .next()
                .unwrap_or(s)
                .trim()
                .to_string()
        })
        .filter(|s| s.chars().count() >= 4 && !is_generic_chat_or_app_title(s))
        .unwrap_or_default();
    if !from_title.is_empty() {
        return from_title.chars().take(28).collect();
    }

    for line in raw_text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || is_llm_code_like_line(trimmed)
            || crate::sensors::clipboard::is_ui_chrome_or_metadata_line(trimmed)
            || crate::sensors::ocr::is_ocr_icon_garbage_line(trimmed)
        {
            continue;
        }
        let no_url = trimmed
            .split("http://")
            .next()
            .unwrap_or(trimmed)
            .split("https://")
            .next()
            .unwrap_or(trimmed)
            .trim();
        if no_url.chars().count() >= 4 && !crate::sensors::ocr::is_ocr_icon_garbage_line(no_url) {
            return no_url.chars().take(28).collect();
        }
    }
    fallback.to_string()
}

pub(crate) fn is_known_commerce_watch_url(url: &str) -> bool {
    let low = url.trim().to_ascii_lowercase();
    [
        "item.jd.com",
        "tmall.com",
        "taobao.com",
        "smzdm.com",
        "damai.cn",
        "maoyan.com",
        "store.steampowered.com",
        "mi.com",
        "vmall.com",
        "apple.com",
        "pinduoduo.com",
        "yangkeduo.com",
    ]
    .iter()
    .any(|dom| low.contains(dom))
}

pub(crate) fn is_llm_code_like_line(line: &str) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return false;
    }
    const PREFIXES: &[&str] = &[
        "import ", "export ", "fn ", "pub fn ", "impl ", "struct ", "enum ", "def ", "class ",
        "SELECT ", "INSERT ", "UPDATE ", "DELETE ", "const ", "let ", "var ", "function ",
        "package ", "use ",
    ];
    if PREFIXES.iter().any(|p| trimmed.starts_with(p)) {
        return true;
    }
    let code_punct = trimmed
        .chars()
        .filter(|c| matches!(c, '{' | '}' | ';'))
        .count();
    code_punct >= 3 || trimmed.contains("=>") || trimmed.contains("->")
}

pub(crate) fn is_llm_past_tense_line(line: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(
            r"(昨天|前天|上周|上个月|去年|刚才|刚刚|已经完成|已完成|已提交|已结束|已过期|开完会|交完了|发布于|发表于|更新于|编辑于|投稿于|上映于|创建于|此前|当年|曾于|已于|已经于|分钟前|小时前|天前|年前|已正式发布|已经发布|成功证明)",
        )
        .unwrap()
    });
    re.is_match(line)
}

/// 识别线上视频/语音会议语境（腾讯会议、飞书会议、Zoom 等无需路程时间）
pub(crate) fn is_online_meeting_context(text: &str, url: Option<&str>) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(
            r"(?i)(腾讯会议|飞书会议|钉钉会议|zoom|teams|google\s*meet|voov|线上会|视频会议|语音会议|入会|会议号)",
        )
        .unwrap()
    });
    if re.is_match(text) {
        return true;
    }
    if let Some(u) = url {
        let low = u.to_ascii_lowercase();
        return low.contains("meeting.tencent.com")
            || low.contains("vc.feishu.cn")
            || low.contains("zoom.us")
            || low.contains("teams.microsoft.com")
            || low.contains("meet.google.com");
    }
    false
}

/// 识别需提前准备/路程时间的线下会议、面试、体检、考试及出行类日程
pub(crate) fn is_meeting_or_travel_context(text: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(
            r"(?i)(开会|会议|腾讯会议|飞书会议|钉钉会议|zoom|teams|例会|站会|晨会|周会|月会|评审|面试|答辩|汇报|培训|上课|考试|体检|讲座|挂号|复诊|复查|接人|接机|接站|值机|登机|赶高铁|赶飞机|集合|聚餐|约饭|家长会|班会|组会|约谈)",
        )
        .unwrap()
    });
    re.is_match(text)
}

/// 剥离视频/图文标题中的 UP 主/专栏括号前缀与平台后缀，提炼可用于全网监控的产品主题词
pub(crate) fn clean_media_subject_title(
    raw_text: &str,
    page_title: Option<&str>,
    fallback: &str,
) -> String {
    let mut base = page_title
        .map(str::trim)
        .filter(|s| !s.is_empty() && !is_generic_chat_or_app_title(s))
        .map(str::to_string)
        .unwrap_or_default();

    if !base.is_empty() {
        for sep in [
            " - 哔哩哔哩",
            "_哔哩哔哩",
            " - bilibili",
            "_bilibili",
            " - YouTube",
            " - IT之家",
            " - 少数派",
            " - 知乎",
            " - 微博",
            " - 小红书",
            " - Google Chrome",
            " - Microsoft Edge",
            " - Mozilla Firefox",
        ] {
            if let Some(pos) = base.find(sep) {
                base = base[..pos].trim().to_string();
            }
        }
        // 剥离开头常见 UP 主/频道标签，如【极客湾】、[科技美学]
        for (open_ch, close_ch) in [('【', '】'), ('[', ']'), ('（', '）')] {
            if base.starts_with(open_ch) {
                if let Some(end_idx) = base.find(close_ch) {
                    let rest = base[end_idx + close_ch.len_utf8()..].trim();
                    if rest.chars().count() >= 4 {
                        base = rest.to_string();
                        break;
                    }
                }
            }
        }
        if base.chars().count() >= 4 {
            return base.chars().take(28).collect();
        }
    }
    clean_passive_title(raw_text, None, fallback)
}

pub(crate) fn clean_todo_line_title(line: &str) -> String {
    static RE_SENDER_PREFIX: OnceLock<Regex> = OnceLock::new();
    static RE_LEADING_FILLER: OnceLock<Regex> = OnceLock::new();
    static RE_TIME_TAIL_STRIP: OnceLock<Regex> = OnceLock::new();

    // 逐段剥离 "[14:22] "、"张三："、"QQ群转发：" 等头部标识，避免贪婪 '+' 吞并正文 "00:09" 的时钟冒号
    let re_sender = RE_SENDER_PREFIX.get_or_init(|| {
        Regex::new(r"^\s*(?:\[\d{1,2}[:：]\d{2}(?:[:：]\d{2})?\]\s*|[^:：\n]{1,18}[：:]\s*)")
            .unwrap()
    });
    let re_filler = RE_LEADING_FILLER.get_or_init(|| {
        Regex::new(r"^(?:@\S+\s+|请大家|请各位|请你|请于|麻烦大家|麻烦你|麻烦把|麻烦|记得|别忘了|别忘|提醒我|提醒一下)[，,\s]*").unwrap()
    });
    let re_leading_time = RE_TIME_TAIL_STRIP.get_or_init(|| {
        Regex::new(r"^(?:(?:今[天日早晚]|明[天日早晚]|后天|大后天|(?:这|本|下)?(?:周|星期)[一二三四五六日天]|每日|每天|天天|每周[一二三四五六日天]|\d{4}[年\-/.]|\d{1,2}[月\-/.]\d{1,2}[日号]?|\d{1,2}[:：]\d{2}|(?:\d{1,2}|[一二两三四五六七八九十]{1,3})点(?:半|\d{1,2}分?)?|\d+\s*(?:个)?小时(?:后|之后)?|\d+\s*分钟?(?:后|之后)?|半\s*(?:个)?小时(?:后|之后)?|一刻钟(?:后|之后)?|等一下|等会儿?|待会儿?|一会儿?|过会儿?|过一下|等下|稍后|回头|晚一点|晚点|忙完|马上|凌晨|早上?|上午|中午|下午|傍晚|晚上?|前|之前|准时|一起)\s*)+").unwrap()
    });

    let mut s = line.trim().to_string();
    s = s
        .split("http://")
        .next()
        .unwrap_or(&s)
        .split("https://")
        .next()
        .unwrap_or(&s)
        .trim()
        .to_string();
    for _ in 0..2 {
        let Some(m) = re_sender.find(&s) else {
            break;
        };
        let matched_trim = m.as_str().trim();
        let is_bracket_ts = matched_trim.starts_with('[');
        let skip_clock_colon = if !is_bracket_ts {
            let before = m.as_str().trim_end();
            let colon_pos = before.rfind([':', '：']).unwrap_or(0);
            let prev_digit = before[..colon_pos]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_ascii_digit());
            let next_digit = s[m.end()..]
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_digit());
            prev_digit && next_digit
        } else {
            false
        };
        if skip_clock_colon
            || (!is_bracket_ts && s.chars().next().is_some_and(|c| c.is_ascii_digit()))
        {
            break;
        }
        let candidate_stripped = s[m.end()..].trim().to_string();
        if candidate_stripped.chars().count() < 4 {
            break;
        }
        s = candidate_stripped;
    }

    for _ in 0..3 {
        let next = re_filler.replace(&s, "").trim().to_string();
        let next2 = re_leading_time.replace(&next, "").trim().to_string();
        if next2 == s || next2.chars().count() < 2 {
            if next != s && next.chars().count() >= 2 {
                s = next;
            }
            break;
        }
        s = next2;
    }

    let core = s
        .split(['。', '！', '!', '\n'])
        .next()
        .unwrap_or(&s)
        .trim();
    let trimmed_core = if let Some((head, tail)) = core.split_once(['，', ',']) {
        if head.chars().count() >= 3
            && (tail.contains("别忘")
                || tail.contains("记得")
                || tail.contains("谢谢")
                || tail.contains("辛苦")
                || tail.contains("收到"))
        {
            head.trim()
        } else {
            core
        }
    } else {
        core
    };

    let final_title = if trimmed_core.chars().count() >= 2 {
        trimmed_core
    } else {
        line.trim()
    };
    final_title.chars().take(26).collect()
}


pub(crate) fn is_finance_or_politics_news_context(text: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(
            r"(?i)(民主党|共和党|特朗普|拜登|白宫|国会|总统|大选|选举|制裁|关税|美联储|加息|降息|\bCPI\b|\bGDP\b|\bIPO\b|股市|A股|美股|纳斯达克|股价|市值|万亿美元|亿美元|估值|财报|复职|辞职|彻查|围剿|洗白|地缘政治|涨停|跌停|牛市|熊市|做空|补仓)",
        )
        .unwrap()
    });
    re.is_match(text)
}

/// 识别搜索引擎、文档知识库、购物车/订单、频道主页与信息流首页等低信号浏览页，
/// 避免仅因页面出现泛时间词/营销词而频繁弹出误报。
pub(crate) fn is_low_signal_browse_or_search_url(url: Option<&str>) -> bool {
    let Some(raw) = url.map(str::trim).filter(|s| !s.is_empty()) else {
        return false;
    };
    let low = raw.to_ascii_lowercase();
    if low.contains("/usage")
        || low.contains("/limits")
        || low.contains("/quota")
        || low.contains("/plan_information")
        || low.contains("/blackboard/")
        || low.contains("/festival/")
        || low.contains("/checkin")
        || low.contains("/activity")
    {
        return false;
    }

    let without_scheme = low
        .strip_prefix("https://")
        .or_else(|| low.strip_prefix("http://"))
        .unwrap_or(&low);
    let authority_and_path = without_scheme.split(['?', '#']).next().unwrap_or("");
    let (host_raw, path_raw) = match authority_and_path.find('/') {
        Some(idx) => (&authority_and_path[..idx], &authority_and_path[idx..]),
        None => (authority_and_path, "/"),
    };
    let host = host_raw.trim_start_matches("www.");

    if low.contains("baidu.com/s")
        || low.contains("google.com/search")
        || low.contains("google.com.hk/search")
        || low.contains("bing.com/search")
        || host.ends_with("duckduckgo.com")
        || low.contains("sogou.com/web")
        || low.contains("so.com/s")
        || host == "search.bilibili.com"
        || host == "s.taobao.com"
        || host == "search.jd.com"
        || host == "list.jd.com"
    {
        return true;
    }

    if matches!(
        host,
        "cart.jd.com" | "order.jd.com" | "trade.taobao.com" | "cart.taobao.com" | "buyertrade.taobao.com"
    ) || (matches!(host, "jd.com" | "taobao.com" | "tmall.com" | "pinduoduo.com" | "smzdm.com")
        && (path_raw == "/" || path_raw.is_empty()))
    {
        return true;
    }

    if matches!(host, "t.bilibili.com" | "space.bilibili.com" | "toutiao.com")
        || (host == "bilibili.com" && (path_raw == "/" || path_raw.is_empty()))
        || low.contains("xiaohongshu.com/explore")
        || low.contains("zhihu.com/hot")
        || low.contains("zhihu.com/follow")
        || low.contains("weibo.com/hot")
    {
        return true;
    }

    const DOC_OR_CODE_HOSTS: &[&str] = &[
        "github.com",
        "gitlab.com",
        "stackoverflow.com",
        "notion.so",
        "docs.qq.com",
        "yuque.com",
        "csdn.net",
        "juejin.cn",
        "cnblogs.com",
    ];
    if DOC_OR_CODE_HOSTS
        .iter()
        .any(|d| host == *d || host.ends_with(&format!(".{d}")))
        || low.contains("feishu.cn/docx")
        || low.contains("feishu.cn/wiki")
    {
        return true;
    }

    false
}

pub(crate) fn is_non_watchable_private_or_doc_context(
    url: Option<&str>,
    page_title: Option<&str>,
) -> bool {
    if is_low_signal_browse_or_search_url(url) {
        return true;
    }

    if let Some(u) = url {
        let low = u.trim().to_ascii_lowercase();
        let is_quota_page =
            low.contains("/usage") || low.contains("/limits") || low.contains("/quota");
        if !is_quota_page
            && [
                "gemini.google.com/app",
                "chatgpt.com/c/",
                "chat.openai.com/c/",
                "claude.ai/chat/",
                "chat.deepseek.com/a/chat/",
                "kimi.moonshot.cn/chat/",
                "tongyi.aliyun.com/qianwen/",
                "grok.com",
                "perplexity.ai",
                "poe.com",
                "doubao.com/chat",
                "yuanbao.tencent.com",
            ]
            .iter()
            .any(|p| low.contains(p))
        {
            return true;
        }
    }

    if let Some(t) = page_title {
        let low = t.trim().to_ascii_lowercase();
        if !low.is_empty()
            && [
                ".docx",
                ".doc",
                ".xlsx",
                ".xls",
                ".pptx",
                ".ppt",
                ".pdf",
                ".md",
                "- word",
                "word preview",
                "- wps",
                "- excel",
                "- powerpoint",
                "adobe acrobat",
                "受保护的视图",
            ]
            .iter()
            .any(|kw| low.contains(kw))
        {
            return true;
        }
    }
    false
}

/// 识别娱乐/弹幕直播间 URL，过滤直播间侧栏「每日签到/抽盲盒」与弹幕返场噪音
pub(crate) fn is_entertainment_livestream_url(url: Option<&str>) -> bool {
    let Some(u) = url else {
        return false;
    };
    let low = u.trim().to_ascii_lowercase();
    [
        "live.bilibili.com/",
        "live.douyin.com/",
        "douyu.com/",
        "huya.com/",
        "twitch.tv/",
    ]
    .iter()
    .any(|p| low.contains(p))
}

pub(crate) fn has_watch_only_intent(text: &str, url: Option<&str>, extra_keywords: &[String]) -> bool {
    static RE_WATCH: OnceLock<Regex> = OnceLock::new();
    static RE_COMMERCE_WATCH_CUE: OnceLock<Regex> = OnceLock::new();
    let re = RE_WATCH.get_or_init(|| {
        Regex::new(
            r"(?i)(暂未上市|敬请期待|即将发售|即将上市|即将开售|即将发布|预计.{0,8}(?:上市|发售|发布|开售|开卖)|正式开售|正式发售|开启预售|开启预约|预售开启|到货通知|降价提醒|等降价|补货通知|二开|回流票|放票通知|维护结束|coming soon|pre-order|preorder|notify me|out of stock|restock|waitlist|maintenance\s+ends?)",
        )
        .unwrap()
    });
    if re.is_match(text) {
        return true;
    }
    let lower = text.to_lowercase();
    for kw in extra_keywords {
        let needle = kw.trim().to_lowercase();
        if !needle.is_empty() && lower.contains(&needle) {
            return true;
        }
    }
    if url.is_some_and(is_known_commerce_watch_url) {
        let re_commerce = RE_COMMERCE_WATCH_CUE.get_or_init(|| {
            Regex::new(r"(补货|缺货|降价|预售|预约|开售|抢购|秒杀|放票)").unwrap()
        });
        return re_commerce.is_match(text);
    }
    false
}

