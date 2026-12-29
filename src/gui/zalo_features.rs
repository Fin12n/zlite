use super::*;
use serde_json::Value;

/// Tab pages inside the Group Management modal (`GroupManage`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum GroupManageTab {
    #[default]
    OverviewAndLink,
    MembersAndRoles,
    PendingAndBlocked,
}

/// Tab pages inside the Zalo PC Utilities Hub modal (`ZaloUtilitiesHub`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum UtilitiesHubTab {
    #[default]
    PrivacySettings,
    BlockedAndAliases,
    ArchivedAndAutoDelete,
    ImportantAndDevices,
    GroupInvAndFriends,
    LanAndBusiness,
}

/// Active modal managed by `ZaloFeatureHub`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum ZaloFeatureModal {
    CreateGroup,
    GroupManage {
        group_id: String,
        group_name: String,
        tab: GroupManageTab,
    },
    CreatePoll {
        group_id: String,
        group_name: String,
    },
    SendContactCard {
        thread_id: String,
        is_group: bool,
    },
    SendLocation {
        thread_id: String,
        is_group: bool,
    },
    E2eeInfo {
        thread_id: String,
        is_group: bool,
        title: String,
    },
    MediaStore {
        thread_id: String,
        title: String,
        media_type: i32,
    },
    GifPicker {
        thread_id: String,
        is_group: bool,
    },
    QuickMessages,
    ConversationLabels,
    ZaloUtilitiesHub {
        tab: UtilitiesHubTab,
    },
    TransferMoney {
        thread_id: String,
        is_group: bool,
    },
    BackupPcMobile,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ParsedRow {
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) subtitle: String,
    pub(crate) url: Option<String>,
    pub(crate) src: i64,
    pub(crate) typ: i64,
}

/// Cleanly extracts structured Vietnamese rows from Zalo JSON API responses (`p1_data`, `media_store`, `blocked_friends`, etc.) without leaking raw JSON.
pub(crate) fn extract_structured_rows(val: &Value) -> Vec<ParsedRow> {
    let mut rows = Vec::new();
    let arr_opt = val
        .as_array()
        .or_else(|| val.get("data").and_then(Value::as_array))
        .or_else(|| val.get("items").and_then(Value::as_array))
        .or_else(|| val.get("list").and_then(Value::as_array))
        .or_else(|| val.get("devices").and_then(Value::as_array))
        .or_else(|| val.get("invitations").and_then(Value::as_array))
        .or_else(|| val.get("recommItems").and_then(Value::as_array))
        .or_else(|| {
            val.get("data")
                .and_then(|d| d.get("items").or_else(|| d.get("list")).or_else(|| d.get("users")).or_else(|| d.get("devices")).or_else(|| d.get("invitations")).or_else(|| d.get("recommItems")))
                .and_then(Value::as_array)
        });

    let Some(arr) = arr_opt else {
        if let Some(map_rows) = profile_map_rows(val) {
            return map_rows;
        }
        if let Some(obj) = val.get("data").and_then(Value::as_object).or_else(|| val.as_object()) {
            for (k, v) in obj.iter().take(40) {
                let s = match v {
                    Value::String(st) => st.clone(),
                    Value::Bool(b) => {
                        if *b {
                            "Đang bật".to_string()
                        } else {
                            "Đang tắt".to_string()
                        }
                    }
                    Value::Number(n) => n.to_string(),
                    _ => continue,
                };
                if !s.is_empty() {
                    rows.push(ParsedRow {
                        id: k.clone(),
                        title: k.clone(),
                        subtitle: s,
                        url: None,
                        src: 0,
                        typ: 0,
                    });
                }
            }
        }
        return rows;
    };

    for item in arr.iter().take(80) {
        if let Some(s) = item.as_str() {
            rows.push(ParsedRow {
                id: s.to_string(),
                title: s.to_string(),
                subtitle: String::new(),
                url: None,
                src: 0,
                typ: 0,
            });
            continue;
        }
        let Some(raw_obj) = item.as_object() else {
            continue;
        };
        let merged_std;
        let obj: &serde_json::Map<String, Value> =
            match raw_obj.get("dataInfo").and_then(Value::as_object) {
                Some(info) => {
                    let mut m = info.clone();
                    for (k, v) in raw_obj.iter() {
                        m.entry(k.clone()).or_insert_with(|| v.clone());
                    }
                    merged_std = m;
                    &merged_std
                }
                None => raw_obj,
            };
        let id = obj
            .get("id")
            .or_else(|| obj.get("userId"))
            .or_else(|| obj.get("uid"))
            .or_else(|| obj.get("msgId"))
            .or_else(|| obj.get("cliMsgId"))
            .or_else(|| obj.get("groupId"))
            .or_else(|| obj.get("grid"))
            .or_else(|| obj.get("topicId"))
            .or_else(|| obj.get("deviceId"))
            .or_else(|| obj.get("bankAccountId"))
            .and_then(|v| {
                v.as_str()
                    .map(str::to_string)
                    .or_else(|| v.as_i64().map(|n| n.to_string()))
            })
            .unwrap_or_default();

        let title = obj
            .get("keyword")
            .or_else(|| obj.get("displayName"))
            .or_else(|| obj.get("zaloName"))
            .or_else(|| obj.get("gname"))
            .or_else(|| obj.get("groupName"))
            .or_else(|| obj.get("name"))
            .or_else(|| obj.get("title"))
            .or_else(|| obj.get("fileName"))
            .or_else(|| obj.get("alias"))
            .or_else(|| obj.get("deviceName"))
            .or_else(|| obj.get("bankName"))
            .or_else(|| obj.get("nameAccBank"))
            .or_else(|| obj.get("content"))
            .or_else(|| obj.get("message"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| {
                if !id.is_empty() {
                    format!("Mục #{id}")
                } else {
                    "Mục dữ liệu".to_string()
                }
            });

        let subtitle = obj
            .get("message")
            .or_else(|| obj.get("desc"))
            .or_else(|| obj.get("description"))
            .or_else(|| obj.get("alias"))
            .or_else(|| obj.get("numAccBank"))
            .or_else(|| obj.get("os"))
            .or_else(|| obj.get("platform"))
            .or_else(|| obj.get("subTitle"))
            .or_else(|| obj.get("url"))
            .or_else(|| obj.get("fReqInfo").and_then(|f| f.get("message")))
            .or_else(|| obj.get("recommInfo").and_then(|f| f.get("message")))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != title.as_str())
            .map(str::to_string)
            .unwrap_or_default();

        let url = obj
            .get("url")
            .or_else(|| obj.get("href"))
            .or_else(|| obj.get("thumb"))
            .or_else(|| obj.get("fileUrl"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| s.starts_with("http://") || s.starts_with("https://"))
            .map(str::to_string);

        let src = obj
            .get("recommSrc")
            .or_else(|| obj.get("src"))
            .and_then(Value::as_i64)
            .unwrap_or(0);
        let typ = obj
            .get("recommType")
            .and_then(Value::as_i64)
            .unwrap_or(0);
        rows.push(ParsedRow {
            id,
            title,
            subtitle,
            url,
            src,
            typ,
        });
    }
    rows
}

fn profile_map_rows(val: &Value) -> Option<Vec<ParsedRow>> {
    let obj = val
        .get("data")
        .and_then(Value::as_object)
        .or_else(|| val.as_object())?;
    let mut rows = Vec::new();
    for (k, v) in obj.iter() {
        let Some(p) = v.as_object() else {
            continue;
        };
        if !p.contains_key("userId") && !p.contains_key("displayName") && !p.contains_key("zaloName") {
            continue;
        }
        let id = p
            .get("userId")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| k.clone());
        let title = p
            .get("displayName")
            .or_else(|| p.get("zaloName"))
            .or_else(|| p.get("name"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("Mục #{id}"));
        let subtitle = p
            .get("fReqInfo")
            .and_then(|f| f.get("message"))
            .or_else(|| p.get("message"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != title.as_str())
            .map(str::to_string)
            .unwrap_or_default();
        rows.push(ParsedRow {
            id,
            title,
            subtitle,
            url: None,
            src: 0,
            typ: 0,
        });
    }
    if rows.is_empty() {
        None
    } else {
        Some(rows)
    }
}

/// Collect direct GIF/image URLs from a Giphy search/trending payload, in order, deduped.
pub(crate) fn extract_gif_urls(val: &Value) -> Vec<String> {
    fn walk(v: &Value, out: &mut Vec<String>) {
        match v {
            Value::Array(arr) => {
                for item in arr {
                    walk(item, out);
                }
            }
            Value::Object(obj) => {
                for key in ["downsized", "original", "fixed_width", "preview_gif"] {
                    if let Some(r) = obj.get(key) {
                        if let Some(u) = r.get("url").or_else(|| r.get("mp4")).and_then(Value::as_str) {
                            if u.starts_with("http") && !out.iter().any(|x| x == u) {
                                out.push(u.to_string());
                            }
                        }
                    }
                }
                for (k, sub) in obj {
                    if matches!(k.as_str(), "url" | "link" | "href" | "thumb" | "fileUrl" | "gifUrl" | "image_url") {
                        if let Some(u) = sub.as_str() {
                            let lower = u.to_ascii_lowercase();
                            if u.starts_with("http")
                                && (lower.contains(".gif") || lower.contains("giphy") || lower.contains("/media/"))
                                && !out.iter().any(|x| x == u)
                            {
                                out.push(u.to_string());
                            }
                            continue;
                        }
                    }
                    walk(sub, out);
                }
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    walk(val, &mut out);
    out.truncate(24);
    out
}

fn extract_group_link_str(val: &Value) -> Option<String> {
    val.get("data")
        .and_then(|d| d.get("link").or_else(|| d.get("url")))
        .or_else(|| val.get("link"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

#[derive(Default)]
pub(super) struct ZaloFeatureHub {
    pub(super) active_modal: Option<ZaloFeatureModal>,

    pub(super) media_store_data: Option<(String, i32, Value)>,
    pub(super) group_link: Option<(String, Value)>,
    pub(super) blocked_friends: Option<Value>,
    pub(super) aliases_data: Option<Value>,
    pub(super) p1_data: HashMap<String, Value>,
    pub(super) e2ee_threads: HashSet<String>,
    pub(super) e2ee_list_loaded: bool,
    pub(super) backup_progress: Option<(usize, usize)>,
    pub(super) backup_result: Option<Result<crate::backup_pc_mobile::BackupExportSummary, String>>,
    pub(super) backup_save_local: bool,
    pub(super) call_screen_share_on: bool,
    pub(super) pending_screen_frame: Option<(u32, u32, Vec<u8>)>,
    pub(super) call_screen_preview: Option<egui::TextureHandle>,
    /// Screen-share preview handles retired this frame. Dropping a
    /// TextureHandle destroys its GPU texture immediately, which panics
    /// wgpu when the same frame's mesh still references it — keep the old
    /// handle alive until the next frame (same pattern as the QR textures).
    pub(super) retired_screen_previews: Vec<egui::TextureHandle>,
    pub(super) call_recording_on: bool,
    pub(super) call_recording_path: Option<String>,
    pub(super) transfer_conf: Option<Value>,
    pub(super) transfer_cards: Option<Value>,
    pub(super) resolved_sender_uids: HashMap<String, HashSet<String>>,

    pub(super) feed_post_draft: String,
    pub(super) feed_post_privacy: i32,
    pub(super) feed_comment_drafts: HashMap<String, String>,
    pub(super) feed_liked_ids: HashSet<String>,

    pub(super) search_filter: String,
    pub(super) selected_uids: HashSet<String>,
    pub(super) group_name_input: String,
    pub(super) group_join_link_input: String,
    pub(super) group_target_uid_input: String,
    pub(super) poll_question: String,
    pub(super) poll_options: Vec<String>,
    pub(super) poll_multi_choice: bool,
    pub(super) poll_allow_add: bool,
    pub(super) poll_anonymous: bool,
    pub(super) poll_pin: bool,
    pub(super) loc_name: String,
    pub(super) loc_address: String,
    pub(super) loc_lat: String,
    pub(super) loc_lon: String,
    pub(super) quick_msg_keyword: String,
    pub(super) quick_msg_body: String,
    pub(super) quick_msg_editing_id: Option<i64>,
    pub(super) quick_fetch_requested: bool,
    pub(super) label_new_name: String,
    pub(super) alias_uid_input: String,
    pub(super) alias_name_input: String,
    pub(super) auto_delete_ttl_secs: i64,
    pub(super) bank_bin_input: String,
    pub(super) bank_num_input: String,
    pub(super) bank_holder_input: String,
    pub(super) privacy_show_online: bool,
    pub(super) privacy_show_seen: bool,
    pub(super) privacy_allow_stranger_msg: bool,
    pub(super) privacy_allow_stranger_call: bool,
    pub(super) account_lang_input: String,
    pub(super) gif_query: String,
    pub(super) gif_loading: bool,
}

impl ZaloFeatureHub {
    pub(super) fn open_create_group(&mut self) {
        self.group_name_input.clear();
        self.group_join_link_input.clear();
        self.search_filter.clear();
        self.selected_uids.clear();
        self.active_modal = Some(ZaloFeatureModal::CreateGroup);
    }

    pub(super) fn open_group_manage(&mut self, group_id: String, group_name: String) {
        self.group_name_input = group_name.clone();
        self.group_target_uid_input.clear();
        self.group_join_link_input.clear();
        self.search_filter.clear();
        self.selected_uids.clear();
        if let Some(tx) = WORKER_TX.get() {
            let _ = tx.send(WorkerCmd::GetGroupLinkDetail {
                group_id: group_id.clone(),
            });
            let _ = tx.send(WorkerCmd::FetchGroupMembers {
                group_id: group_id.clone(),
            });
        }
        self.active_modal = Some(ZaloFeatureModal::GroupManage {
            group_id,
            group_name,
            tab: GroupManageTab::OverviewAndLink,
        });
    }

    pub(super) fn open_create_poll(&mut self, group_id: String, group_name: String) {
        self.poll_question.clear();
        self.poll_options = vec![String::new(), String::new(), String::new()];
        self.poll_multi_choice = true;
        self.poll_allow_add = true;
        self.poll_anonymous = false;
        self.poll_pin = false;
        self.active_modal = Some(ZaloFeatureModal::CreatePoll {
            group_id,
            group_name,
        });
    }

    pub(super) fn open_contact_card(&mut self, thread_id: String, is_group: bool) {
        self.search_filter.clear();
        self.active_modal = Some(ZaloFeatureModal::SendContactCard {
            thread_id,
            is_group,
        });
    }

    pub(super) fn open_send_location(&mut self, thread_id: String, is_group: bool) {
        if self.loc_name.trim().is_empty() {
            self.loc_name = "Hà Nội, Việt Nam".to_string();
            self.loc_address = "Hoàn Kiếm, Hà Nội".to_string();
            self.loc_lat = "21.028511".to_string();
            self.loc_lon = "105.804817".to_string();
        }
        self.active_modal = Some(ZaloFeatureModal::SendLocation {
            thread_id,
            is_group,
        });
    }

    pub(super) fn open_e2ee_info(&mut self, thread_id: String, is_group: bool, title: String) {
        if !self.e2ee_list_loaded {
            if let Some(tx) = WORKER_TX.get() {
                let _ = tx.send(WorkerCmd::FetchE2eeGroups);
            }
        }
        self.active_modal = Some(ZaloFeatureModal::E2eeInfo {
            thread_id,
            is_group,
            title,
        });
    }

    pub(super) fn open_media_store(&mut self, thread_id: String, title: String, media_type: i32) {
        if let Some(tx) = WORKER_TX.get() {
            let _ = tx.send(WorkerCmd::FetchMediaStoreList {
                thread_id: thread_id.clone(),
                media_type,
                limit: 40,
                last_id: None,
            });
        }
        self.active_modal = Some(ZaloFeatureModal::MediaStore {
            thread_id,
            title,
            media_type,
        });
    }

    pub(super) fn open_gif_picker(&mut self, thread_id: String, is_group: bool) {
        self.gif_query.clear();
        self.gif_loading = true;
        if let Some(tx) = WORKER_TX.get() {
            let _ = tx.send(WorkerCmd::SearchGifs {
                keyword: String::new(),
                offset: 0,
                limit: 24,
            });
        }
        self.active_modal = Some(ZaloFeatureModal::GifPicker { thread_id, is_group });
    }

    pub(super) fn open_quick_messages(&mut self) {
        self.quick_msg_keyword.clear();
        self.quick_msg_body.clear();
        self.quick_msg_editing_id = None;
        if let Some(tx) = WORKER_TX.get() {
            let _ = tx.send(WorkerCmd::FetchQuickMessages { version: 0 });
        }
        self.active_modal = Some(ZaloFeatureModal::QuickMessages);
    }

    pub(super) fn quick_shortcut_rows(&self) -> Vec<(String, String)> {
        self.p1_data
            .get("quick_messages")
            .map(extract_structured_rows)
            .unwrap_or_default()
            .into_iter()
            .map(|row| {
                let body = if row.subtitle.is_empty() {
                    row.title.clone()
                } else {
                    row.subtitle
                };
                (row.title, body)
            })
            .collect()
    }

    pub(super) fn open_conversation_labels(&mut self) {
        self.label_new_name.clear();
        if let Some(tx) = WORKER_TX.get() {
            let _ = tx.send(WorkerCmd::FetchConversationLabels);
        }
        self.active_modal = Some(ZaloFeatureModal::ConversationLabels);
    }

    pub(super) fn open_utilities_hub(&mut self, tab: UtilitiesHubTab) {
        self.fetch_utilities_tab_data(tab, None);
        self.active_modal = Some(ZaloFeatureModal::ZaloUtilitiesHub { tab });
    }

    pub(super) fn open_transfer_money(&mut self, thread_id: String, is_group: bool) {
        if let Some(tx) = WORKER_TX.get() {
            let _ = tx.send(WorkerCmd::FetchTransferConf);
            let _ = tx.send(WorkerCmd::FetchBankCards { page: 0, limit: 20 });
        }
        self.active_modal = Some(ZaloFeatureModal::TransferMoney {
            thread_id,
            is_group,
        });
    }

    pub(super) fn open_backup_pc_mobile(&mut self) {
        self.backup_progress = None;
        self.backup_result = None;
        if let Some(tx) = WORKER_TX.get() {
            let _ = tx.send(WorkerCmd::FetchBackupMsgInfo);
        }
        self.active_modal = Some(ZaloFeatureModal::BackupPcMobile);
    }

    fn fetch_utilities_tab_data(&self, tab: UtilitiesHubTab, active_thread_id: Option<&str>) {
        let Some(tx) = WORKER_TX.get() else {
            return;
        };
        match tab {
            UtilitiesHubTab::PrivacySettings => {
                let _ = tx.send(WorkerCmd::FetchAccountSettings);
            }
            UtilitiesHubTab::BlockedAndAliases => {
                let _ = tx.send(WorkerCmd::FetchBlockedFriends { page: 1, count: 50 });
                let _ = tx.send(WorkerCmd::FetchAliases { page: 1, count: 50 });
            }
            UtilitiesHubTab::ArchivedAndAutoDelete => {
                let _ = tx.send(WorkerCmd::FetchArchivedChats { version: 0 });
                let _ = tx.send(WorkerCmd::FetchAutoDeleteConversations);
            }
            UtilitiesHubTab::ImportantAndDevices => {
                let uid = active_thread_id.unwrap_or("").to_string();
                let _ = tx.send(WorkerCmd::FetchImportantMessages {
                    uid,
                    newest_id: None,
                    last_id: None,
                    limit: 30,
                });
                let _ = tx.send(WorkerCmd::FetchLinkedDevices);
            }
            UtilitiesHubTab::GroupInvAndFriends => {
                let _ = tx.send(WorkerCmd::FetchGroupInvBox {
                    page: 1,
                    per_page: 25,
                });
                let _ = tx.send(WorkerCmd::FetchRequestedFriends);
                let _ = tx.send(WorkerCmd::FetchRecommendedFriends);
                let _ = tx.send(WorkerCmd::FetchCloseFriends);
            }
            UtilitiesHubTab::LanAndBusiness => {
                let _ = tx.send(WorkerCmd::FetchLanFriends);
                let _ = tx.send(WorkerCmd::FetchCatalogs);
                let _ = tx.send(WorkerCmd::FetchBusinessAutoReplies);
            }
        }
    }

    pub(super) fn sync_screen_frame_texture(&mut self, ctx: &egui::Context) {
        for old in self.retired_screen_previews.drain(..) {
            crate::gui::park_retired_texture(old);
        }
        if let Some((w, h, bgra)) = self.pending_screen_frame.take() {
            if w > 0 && h > 0 && bgra.len() == (w as usize * h as usize * 4) {
                let mut rgba = vec![0u8; bgra.len()];
                for (dst, src) in rgba.chunks_exact_mut(4).zip(bgra.chunks_exact(4)) {
                    dst[0] = src[2];
                    dst[1] = src[1];
                    dst[2] = src[0];
                    dst[3] = 255;
                }
                let img = egui::ColorImage::from_rgba_unmultiplied(
                    [w as usize, h as usize],
                    &rgba,
                );
                let tex = crate::gui::keep_texture_alive(ctx.load_texture(
                    "call_screen_share_preview",
                    img,
                    TextureOptions::LINEAR,
                ));
                if let Some(old) = self.call_screen_preview.replace(tex) {
                    self.retired_screen_previews.push(old);
                }
            }
        }
        if !self.call_screen_share_on {
            if let Some(old) = self.call_screen_preview.take() {
                self.retired_screen_previews.push(old);
            }
        }
    }
}

fn btn_primary(ui: &mut egui::Ui, label: impl Into<String>, pal: &ThemePalette) -> egui::Response {
    let btn = egui::Button::new(
        RichText::new(label.into())
            .size(12.5)
            .color(pal.primary_fg)
            .strong(),
    )
    .fill(pal.primary)
    .stroke(Stroke::NONE)
    .corner_radius(CornerRadius::same(7))
    .min_size(Vec2::new(0.0, 30.0));
    ui.add(btn).on_hover_cursor(CursorIcon::PointingHand)
}

fn btn_secondary(
    ui: &mut egui::Ui,
    label: impl Into<String>,
    pal: &ThemePalette,
) -> egui::Response {
    let btn = egui::Button::new(
        RichText::new(label.into())
            .size(12.2)
            .color(pal.text_primary),
    )
    .fill(pal.bg_input)
    .stroke(Stroke::new(1.0_f32, pal.border))
    .corner_radius(CornerRadius::same(7))
    .min_size(Vec2::new(0.0, 28.0));
    ui.add(btn).on_hover_cursor(CursorIcon::PointingHand)
}

fn btn_danger(ui: &mut egui::Ui, label: impl Into<String>, pal: &ThemePalette) -> egui::Response {
    let btn = egui::Button::new(
        RichText::new(label.into())
            .size(12.2)
            .color(pal.danger_text)
            .strong(),
    )
    .fill(pal.soft_tint(pal.danger))
    .stroke(Stroke::new(1.0_f32, pal.soft_stroke(pal.danger)))
    .corner_radius(CornerRadius::same(7))
    .min_size(Vec2::new(0.0, 28.0));
    ui.add(btn).on_hover_cursor(CursorIcon::PointingHand)
}

fn hub_nav_item(
    ui: &mut egui::Ui,
    pal: &ThemePalette,
    icon: &str,
    label: &str,
    active: bool,
) -> egui::Response {
    let text = RichText::new(format!("{icon}  {label}"))
        .size(14.0)
        .color(pal.text_primary);
    let text = if active { text.strong() } else { text };
    let fill = if active {
        pal.bg_selected
    } else {
        Color32::TRANSPARENT
    };
    let btn = egui::Button::new(text)
        .fill(fill)
        .stroke(Stroke::NONE)
        .corner_radius(CornerRadius::same(6))
        .min_size(Vec2::new(212.0, 40.0));
    ui.add(btn).on_hover_cursor(CursorIcon::PointingHand)
}

fn hub_switch(ui: &mut egui::Ui, pal: &ThemePalette, value: &mut bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(44.0, 24.0), Sense::click());
    let on = *value;
    let track = if on { pal.primary } else { pal.bg_input_track };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(12), track);
    let knob_x = if on { rect.right() - 13.0 } else { rect.left() + 13.0 };
    ui.painter()
        .circle_filled(Pos2::new(knob_x, rect.center().y), 10.0, Color32::WHITE);
    if resp.clicked() {
        *value = !on;
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

fn hub_section(
    ui: &mut egui::Ui,
    pal: &ThemePalette,
    title: &str,
    desc: &str,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    ui.label(
        RichText::new(title)
            .size(16.0)
            .color(pal.text_primary)
            .strong(),
    );
    if !desc.is_empty() {
        ui.add(
            egui::Label::new(RichText::new(desc).size(13.0).color(pal.text_secondary)).wrap(),
        );
    }
    ui.add_space(8.0);
    add_contents(ui);
    ui.add_space(16.0);
}

fn hub_group(
    ui: &mut egui::Ui,
    pal: &ThemePalette,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    let _resp = egui::Frame::NONE
        .fill(pal.bg_elevated)
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(16, 12))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            add_contents(ui);
        });
    ui.add_space(24.0);
}

fn hub_empty(ui: &mut egui::Ui, pal: &ThemePalette, text: &str) {
    ui.label(RichText::new(text).size(13.0).color(pal.text_muted));
}

fn hub_list_row(
    ui: &mut egui::Ui,
    pal: &ThemePalette,
    title: &str,
    subtitle: &str,
    add_action: impl FnOnce(&mut egui::Ui),
) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.add(
                egui::Label::new(RichText::new(title).size(14.0).color(pal.text_primary))
                    .wrap(),
            );
            if !subtitle.is_empty() {
                ui.add(
                    egui::Label::new(
                        RichText::new(subtitle)
                            .size(13.0)
                            .color(pal.text_secondary),
                    )
                    .wrap(),
                );
            }
        });
        ui.with_layout(Layout::right_to_left(Align::Center), add_action);
    });
    ui.add_space(12.0);
}

fn hub_toggle_row(
    ui: &mut egui::Ui,
    pal: &ThemePalette,
    value: &mut bool,
    title: &str,
    desc: &str,
) {
    ui.horizontal(|ui| {
        let w = (ui.available_width() - 56.0).max(120.0);
        ui.allocate_ui_with_layout(
            Vec2::new(w, 0.0),
            Layout::top_down(Align::Min),
            |ui| {
                ui.add(
                    egui::Label::new(RichText::new(title).size(14.0).color(pal.text_primary))
                        .wrap(),
                );
                ui.add(
                    egui::Label::new(
                        RichText::new(desc)
                            .size(13.0)
                            .color(pal.text_secondary),
                    )
                    .wrap(),
                );
            },
        );
        hub_switch(ui, pal, value);
    });
    ui.add_space(12.0);
}

fn hub_settings_label(key: &str) -> String {
    match key {
        "accept_stranger_call" | "allow_stranger_call" => "Người lạ gọi điện".to_string(),
        "accept_stranger_msg" | "allow_stranger_msg" => "Người lạ nhắn tin".to_string(),
        "display_seen_status" => "Hiển thị trạng thái đã xem".to_string(),
        "show_online_status" | "display_online_status" => "Hiển thị trạng thái trực tuyến".to_string(),
        "add_friend_via_contact" => "Kết bạn qua danh bạ".to_string(),
        "add_friend_via_group" => "Kết bạn qua nhóm".to_string(),
        "add_friend_via_phone" => "Kết bạn qua số điện thoại".to_string(),
        "add_friend_via_qr" => "Kết bạn qua QR".to_string(),
        "archived_chat_status" => "Lưu trữ hội thoại".to_string(),
        "display_on_recommend_friend" => "Hiện trong gợi ý kết bạn".to_string(),
        _ => key.replace('_', " "),
    }
}

pub(super) fn expand_quick_shortcut(text: &str, rows: &[(String, String)]) -> Option<String> {
    let t = text.trim();
    let kw = t.strip_prefix('/')?;
    if kw.is_empty() || kw.chars().any(char::is_whitespace) {
        return None;
    }
    let kw_lc = kw.to_lowercase();
    rows.iter()
        .find(|(k, _)| k.to_lowercase() == kw_lc)
        .map(|(_, b)| b.clone())
}

pub(super) fn quick_shortcut_matches<'a>(
    query: &str,
    rows: &'a [(String, String)],
) -> Vec<&'a (String, String)> {
    let q = query.to_lowercase();
    rows.iter()
        .filter(|(k, _)| k.to_lowercase().starts_with(&q))
        .collect()
}

fn hub_settings_value(v: &str) -> String {
    match v {
        "1" => "Bật".to_string(),
        "0" => "Tắt".to_string(),
        "true" | "True" => "Bật".to_string(),
        "false" | "False" => "Tắt".to_string(),
        _ => v.to_string(),
    }
}

impl ZaloGuiApp {
    /// Renders all active P0–P3 Zalo PC feature modals cleanly above the workspace.
    pub(super) fn render_zalo_feature_modals(
        &mut self,
        ctx: &egui::Context,
        pal: &ThemePalette,
    ) {
        let Some(modal) = self.zf.active_modal.clone() else {
            return;
        };
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.zf.active_modal = None;
            return;
        }

        let screen = ctx.viewport_rect();
        let (title, default_w, default_h): (&str, f32, f32) = match &modal {
            ZaloFeatureModal::CreateGroup => ("Tạo nhóm trò chuyện mới", 480.0, 520.0),
            ZaloFeatureModal::GroupManage { group_name, .. } => {
                let _ = group_name;
                ("Quản lý nhóm & Cộng đồng", 580.0, 560.0)
            }
            ZaloFeatureModal::CreatePoll { .. } => ("Tạo bình chọn nhóm", 460.0, 480.0),
            ZaloFeatureModal::SendContactCard { .. } => ("Gửi danh thiếp bạn bè", 440.0, 460.0),
            ZaloFeatureModal::SendLocation { .. } => ("Chia sẻ vị trí", 450.0, 380.0),
            ZaloFeatureModal::E2eeInfo { .. } => ("Mã hoá đầu-cuối (E2EE)", 460.0, 380.0),
            ZaloFeatureModal::MediaStore { .. } => ("Kho lưu trữ hội thoại", 580.0, 540.0),
            ZaloFeatureModal::GifPicker { .. } => ("Chọn GIF", 540.0, 520.0),
            ZaloFeatureModal::QuickMessages => ("Tin nhắn nhanh (/shortcut)", 540.0, 500.0),
            ZaloFeatureModal::ConversationLabels => ("Thẻ phân loại hội thoại", 460.0, 420.0),
            ZaloFeatureModal::ZaloUtilitiesHub { .. } => ("Trung tâm tiện ích Zalo PC", 800.0, 800.0),
            ZaloFeatureModal::TransferMoney { .. } => ("Thẻ ngân hàng & Chuyển tiền", 520.0, 490.0),
            ZaloFeatureModal::BackupPcMobile => ("Sao lưu tin nhắn PC → Mobile", 480.0, 390.0),
        };

        let mut close_now = false;
        let mut toast_msg: Option<String> = None;
        let win_w = default_w.min((screen.width() - 32.0).max(320.0));
        let win_h = default_h.min((screen.height() - 40.0).max(280.0));
        let modal_rect = Rect::from_center_size(screen.center(), Vec2::new(win_w, win_h));

        egui::Area::new(Id::unique("zalo_feature_modal_backdrop"))
            .order(egui::Order::Middle)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let (r, resp) = ui.allocate_exact_size(screen.size(), Sense::click_and_drag());
                ui.painter()
                    .rect_filled(r, CornerRadius::ZERO, Color32::from_black_alpha(120));
                if resp.clicked() {
                    if let Some(pos) = resp.interact_pointer_pos() {
                        if !modal_rect.contains(pos) {
                            self.zf.active_modal = None;
                        }
                    }
                }
            });

        egui::Window::new(title)
            .id(Id::unique("zalo_feature_modal_window"))
            .order(egui::Order::Foreground)
            .collapsible(false)
            .resizable(false)
            .title_bar(false)
            .fixed_size(Vec2::new(win_w, win_h))
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .frame(
                egui::Frame::NONE
                    .fill(pal.bg_elevated)
                    .stroke(Stroke::new(1.0_f32, pal.border))
                    .corner_radius(CornerRadius::same(12))
                    .shadow(egui::Shadow {
                        offset: [0, 10],
                        blur: 24,
                        spread: 0,
                        color: Color32::from_black_alpha(if pal.is_dark { 110 } else { 45 }),
                    })
                    .inner_margin(Margin::same(16)),
            )
            .show(ctx, |ui| {
                ui.set_min_size(Vec2::new(win_w - 32.0, win_h - 32.0));
                let hub_tab = match &modal {
                    ZaloFeatureModal::ZaloUtilitiesHub { tab } => Some(*tab),
                    _ => None,
                };
                if let Some(tab) = hub_tab {
                    self.render_utilities_hub_shell(ui, pal, tab, &mut close_now, &mut toast_msg);
                    return;
                }
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(title)
                            .size(16.0)
                            .color(pal.text_primary)
                            .strong(),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let cbtn = egui::Button::new(
                            RichText::new(lucide::X)
                                .size(15.0)
                                .color(pal.text_secondary),
                        )
                        .fill(Color32::TRANSPARENT)
                        .stroke(Stroke::NONE)
                        .corner_radius(CornerRadius::same(6))
                        .min_size(Vec2::splat(28.0));
                        if ui
                            .add(cbtn)
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .clicked()
                        {
                            close_now = true;
                        }
                    });
                });
                ui.add_space(6.0);
                ui.separator();
                ui.add_space(8.0);

                egui::ScrollArea::vertical()
                    .id_salt("zalo_feature_modal_body")
                    .auto_shrink([false, false])
                    .max_height(win_h - 90.0)
                    .show(ui, |ui| match modal {
                        ZaloFeatureModal::CreateGroup => {
                            ui.label(
                                RichText::new("Tên nhóm mới:")
                                    .size(12.5)
                                    .color(pal.text_secondary),
                            );
                            ui.add_space(4.0);
                            ui.add(
                                egui::TextEdit::singleline(&mut self.zf.group_name_input)
                                    .hint_text("Ví dụ: Dự án Quý 4, Gia đình…")
                                    .desired_width(f32::INFINITY),
                            );
                            ui.add_space(8.0);
                            ui.add(
                                egui::TextEdit::singleline(&mut self.zf.search_filter)
                                    .hint_text("Tìm bạn bè để thêm vào nhóm…")
                                    .desired_width(f32::INFINITY),
                            );
                            ui.add_space(8.0);
                            let q = self.zf.search_filter.trim().to_lowercase();
                            let friends: Vec<(String, String)> = self
                                .threads
                                .iter()
                                .filter(|t| {
                                    !t.is_group
                                        && !t.id.is_empty()
                                        && !t.name.contains("Cloud của tôi")
                                        && (q.is_empty() || t.name.to_lowercase().contains(&q))
                                })
                                .map(|t| (t.id.clone(), t.name.clone()))
                                .take(50)
                                .collect();
                            for (uid, uname) in friends {
                                let mut checked = self.zf.selected_uids.contains(&uid);
                                if ui.checkbox(&mut checked, format!("{uname} ({uid})")).changed() {
                                    if checked {
                                        self.zf.selected_uids.insert(uid);
                                    } else {
                                        self.zf.selected_uids.remove(&uid);
                                    }
                                }
                            }
                            ui.add_space(12.0);
                            ui.horizontal(|ui| {
                                let can_create = !self.zf.group_name_input.trim().is_empty()
                                    && !self.zf.selected_uids.is_empty();
                                ui.add_enabled_ui(can_create, |ui| {
                                    if btn_primary(
                                        ui,
                                        format!(
                                            "{} Tạo nhóm ({})",
                                            lucide::USERS,
                                            self.zf.selected_uids.len()
                                        ),
                                        pal,
                                    )
                                    .clicked()
                                    {
                                        if let Some(tx) = WORKER_TX.get() {
                                            let _ = tx.send(WorkerCmd::CreateGroup {
                                                name: self.zf.group_name_input.trim().to_string(),
                                                members: self
                                                    .zf
                                                    .selected_uids
                                                    .iter()
                                                    .cloned()
                                                    .collect(),
                                            });
                                        }
                                        toast_msg = Some("Đang tạo nhóm mới…".to_string());
                                        close_now = true;
                                    }
                                });
                            });
                            ui.add_space(14.0);
                            ui.separator();
                            ui.add_space(8.0);
                            ui.label(
                                RichText::new("Hoặc tham gia nhóm qua Link mời Zalo:")
                                    .size(12.5)
                                    .color(pal.text_secondary),
                            );
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.zf.group_join_link_input)
                                        .hint_text("Dán liên kết nhóm…")
                                        .desired_width(300.0),
                                );
                                if btn_secondary(ui, "Tham gia ngay", pal).clicked()
                                    && !self.zf.group_join_link_input.trim().is_empty()
                                {
                                    if let Some(tx) = WORKER_TX.get() {
                                        let _ = tx.send(WorkerCmd::JoinGroupByLink {
                                            link: self.zf.group_join_link_input.trim().to_string(),
                                        });
                                    }
                                    toast_msg = Some("Đang gửi yêu cầu tham gia nhóm…".to_string());
                                }
                                if btn_secondary(ui, "Xem thông tin nhóm", pal)
                                    .on_hover_text("Lấy thông tin nhóm từ link mời mà không tham gia")
                                    .clicked()
                                    && !self.zf.group_join_link_input.trim().is_empty()
                                {
                                    if let Some(tx) = WORKER_TX.get() {
                                        let _ = tx.send(WorkerCmd::GetGroupInfoByLink {
                                            link: self.zf.group_join_link_input.trim().to_string(),
                                            mpage: 0,
                                        });
                                    }
                                    toast_msg = Some("Đang lấy thông tin nhóm từ link…".to_string());
                                }
                            });
                            if let Some((glink, gdata)) = self.zf.group_link.clone() {
                                if glink == self.zf.group_join_link_input.trim() {
                                    ui.add_space(6.0);
                                    for row in extract_structured_rows(&gdata).iter().take(12) {
                                        ui.label(
                                            RichText::new(format!("{}: {}", row.title, row.subtitle))
                                                .size(12.0)
                                                .color(pal.text_primary),
                                        );
                                    }
                                }
                            }
                        }

                        ZaloFeatureModal::GroupManage {
                            group_id,
                            group_name,
                            tab,
                        } => {
                            ui.label(
                                RichText::new(format!("Nhóm: {group_name} ({group_id})"))
                                    .size(13.0)
                                    .color(pal.text_secondary),
                            );
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                for (t, lbl) in [
                                    (GroupManageTab::OverviewAndLink, "Tổng quan & Link mời"),
                                    (GroupManageTab::MembersAndRoles, "Thành viên & Quyền"),
                                    (GroupManageTab::PendingAndBlocked, "Chờ duyệt & Chặn"),
                                ] {
                                    let active = tab == t;
                                    let resp = if active {
                                        btn_primary(ui, lbl, pal)
                                    } else {
                                        btn_secondary(ui, lbl, pal)
                                    };
                                    if resp.clicked() {
                                        if let Some(ZaloFeatureModal::GroupManage {
                                            tab: ref mut cur_tab,
                                            ..
                                        }) = self.zf.active_modal
                                        {
                                            *cur_tab = t;
                                        }
                                        if let Some(tx) = WORKER_TX.get() {
                                            match t {
                                                GroupManageTab::OverviewAndLink => {
                                                    let _ = tx.send(WorkerCmd::GetGroupLinkDetail {
                                                        group_id: group_id.clone(),
                                                    });
                                                }
                                                GroupManageTab::MembersAndRoles => {
                                                    let _ = tx.send(WorkerCmd::FetchGroupMembers {
                                                        group_id: group_id.clone(),
                                                    });
                                                }
                                                GroupManageTab::PendingAndBlocked => {
                                                    let _ = tx.send(
                                                        WorkerCmd::FetchGroupPendingMembers {
                                                            group_id: group_id.clone(),
                                                        },
                                                    );
                                                    let _ = tx.send(
                                                        WorkerCmd::FetchGroupBlockedMembers {
                                                            group_id: group_id.clone(),
                                                            page: 1,
                                                            count: 50,
                                                        },
                                                    );
                                                }
                                            }
                                        }
                                    }
                                }
                            });
                            ui.add_space(10.0);

                            match tab {
                                GroupManageTab::OverviewAndLink => {
                                    ui.horizontal(|ui| {
                                        ui.add(
                                            egui::TextEdit::singleline(
                                                &mut self.zf.group_name_input,
                                            )
                                            .desired_width(300.0),
                                        );
                                        if btn_primary(ui, "Đổi tên nhóm", pal).clicked()
                                            && !self.zf.group_name_input.trim().is_empty()
                                        {
                                            if let Some(tx) = WORKER_TX.get() {
                                                let _ = tx.send(WorkerCmd::UpdateGroupName {
                                                    group_id: group_id.clone(),
                                                    new_name: self
                                                        .zf
                                                        .group_name_input
                                                        .trim()
                                                        .to_string(),
                                                });
                                            }
                                        }
                                    });
                                    ui.add_space(8.0);
                                    if btn_secondary(ui, "Đổi ảnh đại diện nhóm…", pal).clicked()
                                    {
                                        let gid = group_id.clone();
                                        std::thread::spawn(move || {
                                            if let Some(paths) =
                                                crate::gui::attachments::pick_attachments(
                                                    crate::gui::attachments::PickMode::Images,
                                                )
                                            {
                                                if let Some(path) = paths.into_iter().next() {
                                                    if let Some(tx) = WORKER_TX.get() {
                                                        let _ = tx.send(WorkerCmd::UpdateGroupAvatar {
                                                            group_id: gid,
                                                            file_path: path
                                                                .to_string_lossy()
                                                                .to_string(),
                                                            avatar_size: 240,
                                                        });
                                                    }
                                                }
                                            }
                                        });
                                        toast_msg = Some(
                                            "Đang mở hộp thoại chọn ảnh đại diện nhóm…"
                                                .to_string(),
                                        );
                                    }
                                    ui.add_space(10.0);
                                    ui.separator();
                                    ui.add_space(8.0);
                                    let link_str = self
                                        .zf
                                        .group_link
                                        .as_ref()
                                        .filter(|(gid, _)| gid == &group_id)
                                        .and_then(|(_, v)| extract_group_link_str(v))
                                        .unwrap_or_else(|| "Chưa có hoặc đang tắt".to_string());
                                    ui.label(
                                        RichText::new(format!("Link mời nhóm: {link_str}"))
                                            .size(13.0)
                                            .color(pal.link_text),
                                    );
                                    ui.add_space(6.0);
                                    ui.horizontal(|ui| {
                                        if btn_secondary(ui, "Copy link", pal).clicked()
                                            && link_str.starts_with("http")
                                        {
                                            ui.ctx().copy_text(link_str.clone());
                                            toast_msg =
                                                Some("Đã sao chép link mời nhóm".to_string());
                                        }
                                        if btn_primary(ui, "Tạo mới link", pal).clicked() {
                                            if let Some(tx) = WORKER_TX.get() {
                                                let _ = tx.send(WorkerCmd::RenewGroupLink {
                                                    group_id: group_id.clone(),
                                                });
                                            }
                                        }
                                        if btn_danger(ui, "Tắt link mời", pal).clicked() {
                                            if let Some(tx) = WORKER_TX.get() {
                                                let _ = tx.send(WorkerCmd::DisableGroupLink {
                                                    group_id: group_id.clone(),
                                                });
                                            }
                                        }
                                    });
                                    ui.add_space(12.0);
                                    ui.separator();
                                    ui.add_space(8.0);
                                    ui.horizontal(|ui| {
                                        if btn_secondary(ui, "Nâng cấp Cộng đồng", pal).clicked()
                                        {
                                            if let Some(tx) = WORKER_TX.get() {
                                                let _ = tx.send(WorkerCmd::UpgradeGroupToCommunity {
                                                    group_id: group_id.clone(),
                                                });
                                            }
                                        }
                                        if btn_danger(ui, "Giải tán nhóm", pal).clicked() {
                                            if let Some(tx) = WORKER_TX.get() {
                                                let _ = tx.send(WorkerCmd::DisperseGroup {
                                                    group_id: group_id.clone(),
                                                });
                                            }
                                            close_now = true;
                                        }
                                    });
                                }

                                GroupManageTab::MembersAndRoles => {
                                    ui.horizontal(|ui| {
                                        ui.add(
                                            egui::TextEdit::singleline(
                                                &mut self.zf.group_target_uid_input,
                                            )
                                            .hint_text("Nhập UID thành viên để mời…")
                                            .desired_width(280.0),
                                        );
                                        if btn_primary(ui, "Mời vào nhóm", pal).clicked()
                                            && !self.zf.group_target_uid_input.trim().is_empty()
                                        {
                                            if let Some(tx) = WORKER_TX.get() {
                                                let _ = tx.send(WorkerCmd::InviteGroupMembers {
                                                    group_id: group_id.clone(),
                                                    members: vec![self
                                                        .zf
                                                        .group_target_uid_input
                                                        .trim()
                                                        .to_string()],
                                                });
                                            }
                                        }
                                    });
                                    ui.add_space(8.0);
                                    let members = self
                                        .group_members_map
                                        .get(&group_id)
                                        .cloned()
                                        .unwrap_or_default();
                                    if members.is_empty() {
                                        ui.label(
                                            RichText::new("Đang tải danh sách thành viên nhóm…")
                                                .size(12.5)
                                                .color(pal.text_muted),
                                        );
                                    } else {
                                        for m in members.iter().take(60) {
                                            let is_owner = m.role.eq_ignore_ascii_case("creator");
                                            let is_admin = m.role.eq_ignore_ascii_case("admin");
                                            let role = if is_owner {
                                                "Trưởng nhóm"
                                            } else if is_admin {
                                                "Phó nhóm"
                                            } else {
                                                "Thành viên"
                                            };
                                            egui::Frame::NONE
                                                .fill(pal.bg_input)
                                                .stroke(Stroke::new(1.0_f32, pal.border))
                                                .corner_radius(CornerRadius::same(8))
                                                .inner_margin(Margin::symmetric(10, 6))
                                                .show(ui, |ui| {
                                                    ui.horizontal(|ui| {
                                                        ui.vertical(|ui| {
                                                            ui.label(
                                                                RichText::new(format!(
                                                                    "{} · {role}",
                                                                    m.name
                                                                ))
                                                                .size(12.8)
                                                                .color(pal.text_primary)
                                                                .strong(),
                                                            );
                                                            ui.label(
                                                                RichText::new(&m.id)
                                                                    .size(11.0)
                                                                    .color(pal.text_muted),
                                                            );
                                                        });
                                                        ui.with_layout(
                                                            Layout::right_to_left(Align::Center),
                                                            |ui| {
                                                                if !is_owner {
                                                                    if btn_danger(ui, "Mời ra", pal)
                                                                        .clicked()
                                                                    {
                                                                        if let Some(tx) =
                                                                            WORKER_TX.get()
                                                                        {
                                                                            let _ = tx.send(
                                                                                WorkerCmd::KickGroupMembers {
                                                                                    group_id: group_id.clone(),
                                                                                    members: vec![m.id.clone()],
                                                                                },
                                                                            );
                                                                        }
                                                                    }
                                                                    let toggle_lbl = if is_admin {
                                                                        "Gỡ phó"
                                                                    } else {
                                                                        "Phó nhóm"
                                                                    };
                                                                    if btn_secondary(
                                                                        ui,
                                                                        toggle_lbl,
                                                                        pal,
                                                                    )
                                                                    .clicked()
                                                                    {
                                                                        if let Some(tx) =
                                                                            WORKER_TX.get()
                                                                        {
                                                                            let _ = tx.send(
                                                                                WorkerCmd::UpdateGroupAdmins {
                                                                                    group_id: group_id.clone(),
                                                                                    members: vec![m.id.clone()],
                                                                                    add: !is_admin,
                                                                                },
                                                                            );
                                                                        }
                                                                    }
                                                                    if btn_secondary(
                                                                        ui,
                                                                        "Chuyển trưởng",
                                                                        pal,
                                                                    )
                                                                    .clicked()
                                                                    {
                                                                        if let Some(tx) =
                                                                            WORKER_TX.get()
                                                                        {
                                                                            let _ = tx.send(
                                                                                WorkerCmd::ChangeGroupOwner {
                                                                                    group_id: group_id.clone(),
                                                                                    new_admin_id: m.id.clone(),
                                                                                },
                                                                            );
                                                                        }
                                                                    }
                                                                }
                                                            },
                                                        );
                                                    });
                                                });
                                            ui.add_space(4.0);
                                        }
                                    }
                                    ui.add_space(8.0);
                                    ui.separator();
                                    ui.add_space(6.0);
                                    ui.horizontal(|ui| {
                                        if btn_secondary(
                                            ui,
                                            "Khóa chỉ trưởng/phó nhóm nhắn tin",
                                            pal,
                                        )
                                        .clicked()
                                        {
                                            if let Some(tx) = WORKER_TX.get() {
                                                let _ = tx.send(WorkerCmd::UpdateGroupSettings {
                                                    group_id: group_id.clone(),
                                                    settings: serde_json::json!({ "lockSendMsg": 1 }),
                                                });
                                            }
                                        }
                                        if btn_secondary(ui, "Mở quyền nhắn tin", pal).clicked() {
                                            if let Some(tx) = WORKER_TX.get() {
                                                let _ = tx.send(WorkerCmd::UpdateGroupSettings {
                                                    group_id: group_id.clone(),
                                                    settings: serde_json::json!({ "lockSendMsg": 0 }),
                                                });
                                            }
                                        }
                                    });
                                }

                                GroupManageTab::PendingAndBlocked => {
                                    ui.label(
                                        RichText::new("Thành viên đang chờ duyệt:")
                                            .size(13.0)
                                            .color(pal.text_primary)
                                            .strong(),
                                    );
                                    ui.add_space(4.0);
                                    let pending = self
                                        .zf
                                        .p1_data
                                        .get("pending_mems")
                                        .map(extract_structured_rows)
                                        .unwrap_or_default();
                                    if pending.is_empty() {
                                        ui.label(
                                            RichText::new("Không có thành viên chờ duyệt.")
                                                .size(12.2)
                                                .color(pal.text_muted),
                                        );
                                    } else {
                                        for row in pending {
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    RichText::new(format!(
                                                        "{} ({})",
                                                        row.title, row.id
                                                    ))
                                                    .size(12.5)
                                                    .color(pal.text_primary),
                                                );
                                                if btn_primary(ui, "Duyệt", pal).clicked() {
                                                    if let Some(tx) = WORKER_TX.get() {
                                                        let _ = tx.send(
                                                            WorkerCmd::ReviewGroupPendingMembers {
                                                                group_id: group_id.clone(),
                                                                members: vec![row.id.clone()],
                                                                approve: true,
                                                            },
                                                        );
                                                    }
                                                }
                                                if btn_danger(ui, "Từ chối", pal).clicked() {
                                                    if let Some(tx) = WORKER_TX.get() {
                                                        let _ = tx.send(
                                                            WorkerCmd::ReviewGroupPendingMembers {
                                                                group_id: group_id.clone(),
                                                                members: vec![row.id.clone()],
                                                                approve: false,
                                                            },
                                                        );
                                                    }
                                                }
                                            });
                                        }
                                    }
                                    ui.add_space(10.0);
                                    ui.separator();
                                    ui.add_space(6.0);
                                    ui.label(
                                        RichText::new("Thành viên bị chặn trong nhóm:")
                                            .size(13.0)
                                            .color(pal.text_primary)
                                            .strong(),
                                    );
                                    ui.add_space(4.0);
                                    let blocked = self
                                        .zf
                                        .p1_data
                                        .get("blocked_mems")
                                        .map(extract_structured_rows)
                                        .unwrap_or_default();
                                    if blocked.is_empty() {
                                        ui.label(
                                            RichText::new("Danh sách chặn trống.")
                                                .size(12.2)
                                                .color(pal.text_muted),
                                        );
                                    } else {
                                        for row in blocked {
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    RichText::new(format!(
                                                        "{} ({})",
                                                        row.title, row.id
                                                    ))
                                                    .size(12.5)
                                                    .color(pal.text_primary),
                                                );
                                                if btn_secondary(ui, "Bỏ chặn", pal).clicked() {
                                                    if let Some(tx) = WORKER_TX.get() {
                                                        let _ = tx.send(
                                                            WorkerCmd::SetGroupBlockedMembers {
                                                                group_id: group_id.clone(),
                                                                members: vec![row.id.clone()],
                                                                block: false,
                                                            },
                                                        );
                                                    }
                                                }
                                            });
                                        }
                                    }
                                }
                            }
                        }

                        ZaloFeatureModal::CreatePoll {
                            group_id,
                            group_name,
                        } => {
                            ui.label(
                                RichText::new(format!("Nhóm: {group_name}"))
                                    .size(12.5)
                                    .color(pal.text_secondary),
                            );
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new("Câu hỏi bình chọn:")
                                    .size(12.5)
                                    .color(pal.text_primary),
                            );
                            ui.add(
                                egui::TextEdit::singleline(&mut self.zf.poll_question)
                                    .hint_text("Hôm nay đi ăn gì?")
                                    .desired_width(f32::INFINITY),
                            );
                            ui.add_space(8.0);
                            ui.label(
                                RichText::new("Các lựa chọn:")
                                    .size(12.5)
                                    .color(pal.text_primary),
                            );
                            let mut remove_ix = None;
                            for (idx, opt) in self.zf.poll_options.iter_mut().enumerate() {
                                ui.horizontal(|ui| {
                                    ui.add(
                                        egui::TextEdit::singleline(opt)
                                            .hint_text(format!("Lựa chọn {}", idx + 1))
                                            .desired_width(340.0),
                                    );
                                    if btn_secondary(ui, "X", pal).clicked() {
                                        remove_ix = Some(idx);
                                    }
                                });
                            }
                            if let Some(ix) = remove_ix {
                                if self.zf.poll_options.len() > 2 {
                                    self.zf.poll_options.remove(ix);
                                }
                            }
                            if self.zf.poll_options.len() < 8
                                && btn_secondary(ui, "+ Thêm lựa chọn", pal).clicked()
                            {
                                self.zf.poll_options.push(String::new());
                            }
                            ui.add_space(8.0);
                            ui.checkbox(&mut self.zf.poll_multi_choice, "Cho phép chọn nhiều phương án");
                            ui.checkbox(&mut self.zf.poll_allow_add, "Cho phép thành viên thêm phương án");
                            ui.checkbox(&mut self.zf.poll_anonymous, "Bình chọn ẩn danh");
                            ui.checkbox(&mut self.zf.poll_pin, "Ghim bình chọn lên bảng tin nhóm");
                            ui.add_space(10.0);
                            let valid_opts: Vec<String> = self
                                .zf
                                .poll_options
                                .iter()
                                .map(|s| s.trim().to_string())
                                .filter(|s| !s.is_empty())
                                .collect();
                            let can_send =
                                !self.zf.poll_question.trim().is_empty() && valid_opts.len() >= 2;
                            ui.add_enabled_ui(can_send, |ui| {
                                if btn_primary(ui, "Tạo bình chọn", pal).clicked() {
                                    if let Some(tx) = WORKER_TX.get() {
                                        let _ = tx.send(WorkerCmd::CreatePoll {
                                            epoch: self.active_account_epoch,
                                            group_id: group_id.clone(),
                                            input: crate::poll::CreatePollInput {
                                                question: self.zf.poll_question.trim().to_string(),
                                                options: valid_opts,
                                                expired_time: 0,
                                                pin_act: self.zf.poll_pin,
                                                allow_multi_choices: self.zf.poll_multi_choice,
                                                allow_add_new_option: self.zf.poll_allow_add,
                                                is_anonymous: self.zf.poll_anonymous,
                                                is_hide_vote_preview: false,
                                            },
                                        });
                                    }
                                    toast_msg = Some("Đang tạo bình chọn nhóm…".to_string());
                                    close_now = true;
                                }
                            });
                        }

                        ZaloFeatureModal::SendContactCard {
                            thread_id,
                            is_group,
                        } => {
                            ui.add(
                                egui::TextEdit::singleline(&mut self.zf.search_filter)
                                    .hint_text("Tìm tên bạn bè để gửi danh thiếp…")
                                    .desired_width(f32::INFINITY),
                            );
                            ui.add_space(8.0);
                            let q = self.zf.search_filter.trim().to_lowercase();
                            let friends: Vec<(String, String)> = self
                                .threads
                                .iter()
                                .filter(|t| {
                                    !t.is_group
                                        && !t.id.is_empty()
                                        && !t.name.contains("Cloud của tôi")
                                        && (q.is_empty() || t.name.to_lowercase().contains(&q))
                                })
                                .map(|t| (t.id.clone(), t.name.clone()))
                                .take(40)
                                .collect();
                            for (uid, uname) in friends {
                                egui::Frame::NONE
                                    .fill(pal.bg_input)
                                    .stroke(Stroke::new(1.0_f32, pal.border))
                                    .corner_radius(CornerRadius::same(8))
                                    .inner_margin(Margin::symmetric(10, 6))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(uname)
                                                    .size(13.0)
                                                    .color(pal.text_primary)
                                                    .strong(),
                                            );
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    if btn_primary(ui, "Gửi danh thiếp", pal)
                                                        .clicked()
                                                    {
                                                        if let Some(tx) = WORKER_TX.get() {
                                                            let _ = tx.send(
                                                                WorkerCmd::SendContactCard {
                                                                    thread_id: thread_id.clone(),
                                                                    is_group,
                                                                    contact_uid: uid.clone(),
                                                                },
                                                            );
                                                        }
                                                        toast_msg =
                                                            Some("Đã gửi danh thiếp".to_string());
                                                        close_now = true;
                                                    }
                                                },
                                            );
                                        });
                                    });
                                ui.add_space(4.0);
                            }
                        }

                        ZaloFeatureModal::SendLocation {
                            thread_id,
                            is_group,
                        } => {
                            ui.label(
                                RichText::new("Mẫu vị trí nhanh:")
                                    .size(12.2)
                                    .color(pal.text_secondary),
                            );
                            ui.horizontal(|ui| {
                                for (name, addr, lat, lon) in [
                                    (
                                        "Hà Nội",
                                        "Hoàn Kiếm, Hà Nội",
                                        "21.028511",
                                        "105.804817",
                                    ),
                                    (
                                        "TP. Hồ Chí Minh",
                                        "Quận 1, TP.HCM",
                                        "10.776889",
                                        "106.700806",
                                    ),
                                    ("Đà Nẵng", "Hải Châu, Đà Nẵng", "16.054407", "108.202167"),
                                ] {
                                    if btn_secondary(ui, name, pal).clicked() {
                                        self.zf.loc_name = format!("{name}, Việt Nam");
                                        self.zf.loc_address = addr.to_string();
                                        self.zf.loc_lat = lat.to_string();
                                        self.zf.loc_lon = lon.to_string();
                                    }
                                }
                            });
                            ui.add_space(8.0);
                            ui.label(RichText::new("Tên địa điểm:").size(12.2));
                            ui.add(
                                egui::TextEdit::singleline(&mut self.zf.loc_name)
                                    .desired_width(f32::INFINITY),
                            );
                            ui.add_space(4.0);
                            ui.label(RichText::new("Địa chỉ chi tiết:").size(12.2));
                            ui.add(
                                egui::TextEdit::singleline(&mut self.zf.loc_address)
                                    .desired_width(f32::INFINITY),
                            );
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                ui.label("Vĩ độ:");
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.zf.loc_lat)
                                        .desired_width(120.0),
                                );
                                ui.label("Kinh độ:");
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.zf.loc_lon)
                                        .desired_width(120.0),
                                );
                            });
                            ui.add_space(12.0);
                            if btn_primary(ui, "Gửi vị trí vào đoạn chat", pal).clicked() {
                                let lat = self.zf.loc_lat.trim().parse::<f64>().unwrap_or(21.028511);
                                let lon = self.zf.loc_lon.trim().parse::<f64>().unwrap_or(105.804817);
                                if let Some(tx) = WORKER_TX.get() {
                                    let _ = tx.send(WorkerCmd::SendLocation {
                                        thread_id: thread_id.clone(),
                                        is_group,
                                        lat,
                                        lon,
                                        name: self.zf.loc_name.trim().to_string(),
                                        address: self.zf.loc_address.trim().to_string(),
                                    });
                                }
                                toast_msg = Some("Đang gửi vị trí…".to_string());
                                close_now = true;
                            }
                        }

                        ZaloFeatureModal::E2eeInfo {
                            thread_id,
                            is_group,
                            title: tname,
                        } => {
                            let enabled = self.zf.e2ee_threads.contains(&thread_id);
                            ui.label(
                                RichText::new(format!("Hội thoại: {tname}"))
                                    .size(13.5)
                                    .color(pal.text_primary)
                                    .strong(),
                            );
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new(if enabled {
                                    "Trạng thái: Tin nhắn được mã hoá đầu-cuối bằng Signal (X3DH + Double Ratchet cho 1-1, Sender Key cho nhóm) khi socket đang kết nối; nếu socket mất kết nối, app tạm gửi thường để không gián đoạn."
                                } else {
                                    "Trạng thái: Cờ máy chủ đang tắt cho hội thoại này — tin nhắn vẫn được mã hoá đầu-cuối khi gửi trong app (mã hoá diễn ra trên máy này trước khi gửi)."
                                })
                                .size(12.8)
                                .color(if enabled {
                                    pal.accent_online
                                } else {
                                    pal.text_secondary
                                }),
                            )
                            .on_hover_text("Mã hoá diễn ra trên máy này bằng Signal trước khi gửi; nút này chỉ đổi cờ phía máy chủ.");
                            ui.add_space(10.0);
                            ui.horizontal(|ui| {
                                let action_lbl = if enabled {
                                    "Tắt cờ E2EE trên máy chủ"
                                } else {
                                    "Bật cờ E2EE trên máy chủ"
                                };
                                let resp = if enabled {
                                    btn_danger(ui, action_lbl, pal)
                                } else {
                                    btn_primary(ui, action_lbl, pal)
                                };
                                if resp.clicked() {
                                    if let Some(tx) = WORKER_TX.get() {
                                        let _ = tx.send(WorkerCmd::SetThreadE2ee {
                                            thread_id: thread_id.clone(),
                                            is_group,
                                            enable: !enabled,
                                        });
                                    }
                                    toast_msg =
                                        Some("Đang cập nhật cờ E2EE trên máy chủ…".to_string());
                                }
                                if btn_secondary(ui, "Đồng bộ E2EE", pal).clicked() {
                                    if let Some(tx) = WORKER_TX.get() {
                                        let _ = tx.send(WorkerCmd::FetchE2eeGroups);
                                    }
                                }
                            });
                            ui.add_space(12.0);
                            ui.separator();
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new(format!(
                                    "Hội thoại đã bật E2EE ({}):",
                                    self.zf.e2ee_threads.len()
                                ))
                                .size(12.5)
                                .color(pal.text_secondary),
                            );
                            for eid in self.zf.e2ee_threads.iter().take(20) {
                                let ename = self
                                    .threads
                                    .iter()
                                    .find(|t| &t.id == eid)
                                    .map(|t| t.name.as_str())
                                    .unwrap_or(eid.as_str());
                                ui.label(
                                    RichText::new(format!("• {ename} ({eid})"))
                                        .size(12.0)
                                        .color(pal.text_primary),
                                );
                            }
                        }

                        ZaloFeatureModal::GifPicker {
                            thread_id,
                            is_group,
                        } => {
                            ui.label(
                                RichText::new("Tìm GIF qua Giphy của Zalo. Bấm một GIF để gửi ngay vào hội thoại hiện tại.")
                                    .size(12.2)
                                    .color(pal.text_secondary),
                            );
                            ui.add_space(8.0);
                            let mut do_search = false;
                            ui.horizontal(|ui| {
                                let resp = ui.add_sized(
                                    [ui.available_width() - 104.0, 30.0],
                                    egui::TextEdit::singleline(&mut self.zf.gif_query)
                                        .hint_text("Từ khoá GIF… (trống = thịnh hành)"),
                                );
                                if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                                    do_search = true;
                                }
                                if ui
                                    .add_sized([96.0, 30.0], egui::Button::new(RichText::new("Tìm GIF").size(12.2).color(pal.primary_fg)).fill(pal.primary).corner_radius(CornerRadius::same(7)))
                                    .clicked()
                                {
                                    do_search = true;
                                }
                            });
                            if do_search {
                                self.zf.gif_loading = true;
                                if let Some(tx) = WORKER_TX.get() {
                                    let _ = tx.send(WorkerCmd::SearchGifs {
                                        keyword: self.zf.gif_query.trim().to_string(),
                                        offset: 0,
                                        limit: 24,
                                    });
                                }
                            }
                            ui.add_space(8.0);
                            if self.zf.gif_loading {
                                ui.horizontal(|ui| {
                                    ui.spinner();
                                    ui.label(RichText::new("Đang tải GIF…").size(12.2).color(pal.text_secondary));
                                });
                            }
                            let urls = self
                                .zf
                                .p1_data
                                .get("gifs")
                                .map(extract_gif_urls)
                                .unwrap_or_default();
                            if urls.is_empty() && !self.zf.gif_loading {
                                ui.label(
                                    RichText::new("Chưa có GIF nào. Hãy nhập từ khoá rồi bấm “Tìm GIF”.")
                                        .size(12.2)
                                        .color(pal.text_muted),
                                );
                            }
                            egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                                for chunk in urls.chunks(3) {
                                    ui.horizontal(|ui| {
                                        for (idx, url) in chunk.iter().enumerate() {
                                            let n = urls.iter().position(|u| u == url).unwrap_or(idx) + 1;
                                            let tex_key = self.request_hd_texture(url);
                                            let (cell_rect, cell_resp) = ui.allocate_exact_size(
                                                Vec2::new(150.0, 64.0),
                                                Sense::click(),
                                            );
                                            let painter = ui.painter_at(cell_rect);
                                            painter.rect_filled(
                                                cell_rect,
                                                CornerRadius::same(8),
                                                pal.bg_input,
                                            );
                                            painter.rect_stroke(
                                                cell_rect,
                                                CornerRadius::same(8),
                                                Stroke::new(1.0_f32, pal.border),
                                                egui::StrokeKind::Middle,
                                            );
                                            let mut drew_thumb = false;
                                            if let Some(k) = tex_key.as_ref() {
                                                if let Some(tex) = self.sticker_textures.get(k) {
                                                    let tsize = tex.resolution_vec2();
                                                    let taspect = if tsize.y > 0.0 {
                                                        tsize.x / tsize.y
                                                    } else {
                                                        16.0 / 9.0
                                                    };
                                                    let caspect = cell_rect.width() / cell_rect.height().max(1.0);
                                                    let uv = if taspect > caspect {
                                                        let frac = caspect / taspect;
                                                        let m = (1.0 - frac) * 0.5;
                                                        Rect::from_min_max(
                                                            Pos2::new(m, 0.0),
                                                            Pos2::new(1.0 - m, 1.0),
                                                        )
                                                    } else {
                                                        let frac = taspect / caspect;
                                                        let m = (1.0 - frac) * 0.5;
                                                        Rect::from_min_max(
                                                            Pos2::new(0.0, m),
                                                            Pos2::new(1.0, 1.0 - m),
                                                        )
                                                    };
                                                    painter.image(
                                                        tex.id(),
                                                        cell_rect.shrink(2.0),
                                                        uv,
                                                        Color32::WHITE,
                                                    );
                                                    drew_thumb = true;
                                                }
                                            }
                                            if !drew_thumb {
                                                draw_lucide_icon(
                                                    &painter,
                                                    Pos2::new(cell_rect.center().x, cell_rect.center().y - 7.0),
                                                    lucide::FILM,
                                                    17.0,
                                                    pal.text_secondary,
                                                );
                                                painter.text(
                                                    Pos2::new(cell_rect.center().x, cell_rect.bottom() - 12.0),
                                                    egui::Align2::CENTER_CENTER,
                                                    format!("GIF {n}"),
                                                    FontId::proportional(10.5),
                                                    pal.text_secondary,
                                                );
                                            }
                                            if cell_resp.hovered() {
                                                painter.rect_stroke(
                                                    cell_rect,
                                                    CornerRadius::same(8),
                                                    Stroke::new(1.4_f32, pal.primary),
                                                    egui::StrokeKind::Middle,
                                                );
                                            }
                                            let resp = cell_resp
                                                .on_hover_cursor(CursorIcon::PointingHand)
                                                .on_hover_text(url.as_str());
                                            if resp.clicked() {
                                                if let Some(tx) = WORKER_TX.get() {
                                                    let _ = tx.send(WorkerCmd::SendGifUrl {
                                                        to_id: thread_id.clone(),
                                                        is_group,
                                                        url: url.clone(),
                                                    });
                                                }
                                                toast_msg = Some("Đang gửi GIF…".to_string());
                                                close_now = true;
                                            }
                                        }
                                    });
                                    ui.add_space(6.0);
                                }
                            });
                        }

                        ZaloFeatureModal::MediaStore {
                            thread_id,
                            title: tname,
                            media_type,
                        } => {
                            ui.label(
                                RichText::new(format!("Kho lưu trữ máy chủ: {tname}"))
                                    .size(12.8)
                                    .color(pal.text_secondary),
                            );
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                for (mt, lbl) in
                                    [(0, "Ảnh / Video"), (1, "Tài liệu / File"), (2, "Liên kết")]
                                {
                                    let resp = if media_type == mt {
                                        btn_primary(ui, lbl, pal)
                                    } else {
                                        btn_secondary(ui, lbl, pal)
                                    };
                                    if resp.clicked() {
                                        if let Some(ZaloFeatureModal::MediaStore {
                                            media_type: ref mut cur_mt,
                                            ..
                                        }) = self.zf.active_modal
                                        {
                                            *cur_mt = mt;
                                        }
                                        if let Some(tx) = WORKER_TX.get() {
                                            let _ = tx.send(WorkerCmd::FetchMediaStoreList {
                                                thread_id: thread_id.clone(),
                                                media_type: mt,
                                                limit: 40,
                                                last_id: None,
                                            });
                                        }
                                    }
                                }
                                if btn_secondary(ui, "Xem trước nhanh", pal)
                                    .on_hover_text("Tải bản xem trước rút gọn của mọi loại mục trong kho")
                                    .clicked()
                                {
                                    if let Some(ZaloFeatureModal::MediaStore {
                                        media_type: ref mut cur_mt,
                                        ..
                                    }) = self.zf.active_modal
                                    {
                                        *cur_mt = -1;
                                    }
                                    if let Some(tx) = WORKER_TX.get() {
                                        let _ = tx.send(WorkerCmd::FetchMediaStorePreview {
                                            thread_id: thread_id.clone(),
                                            limit: 20,
                                        });
                                    }
                                }
                            });
                            ui.add_space(8.0);
                            let rows = self
                                .zf
                                .media_store_data
                                .as_ref()
                                .filter(|(tid, mt, _)| tid == &thread_id && *mt == media_type)
                                .map(|(_, _, v)| extract_structured_rows(v))
                                .unwrap_or_default();
                            if rows.is_empty() {
                                ui.label(
                                    RichText::new("Chưa có mục nào hoặc đang tải từ máy chủ…")
                                        .size(12.5)
                                        .color(pal.text_muted),
                                );
                            } else {
                                for row in rows {
                                    egui::Frame::NONE
                                        .fill(pal.bg_input)
                                        .stroke(Stroke::new(1.0_f32, pal.border))
                                        .corner_radius(CornerRadius::same(8))
                                        .inner_margin(Margin::symmetric(10, 6))
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                ui.vertical(|ui| {
                                                    ui.label(
                                                        RichText::new(&row.title)
                                                            .size(12.5)
                                                            .color(pal.text_primary)
                                                            .strong(),
                                                    );
                                                    if !row.subtitle.is_empty() {
                                                        ui.label(
                                                            RichText::new(&row.subtitle)
                                                                .size(11.5)
                                                                .color(pal.text_secondary),
                                                        );
                                                    }
                                                });
                                                ui.with_layout(
                                                    Layout::right_to_left(Align::Center),
                                                    |ui| {
                                                        if !row.id.is_empty()
                                                            && btn_danger(ui, "Xóa", pal).clicked()
                                                        {
                                                            if let Some(tx) = WORKER_TX.get() {
                                                                let _ = tx.send(
                                                                    WorkerCmd::RemoveMediaStoreItem {
                                                                        thread_id: thread_id.clone(),
                                                                        media_type,
                                                                        media_id: row.id.clone(),
                                                                    },
                                                                );
                                                            }
                                                        }
                                                        if let Some(u) = &row.url {
                                                            if btn_secondary(ui, "Mở", pal).clicked()
                                                            {
                                                                let _ = self.open_url_safely(u);
                                                            }
                                                        }
                                                    },
                                                );
                                            });
                                        });
                                    ui.add_space(4.0);
                                }
                            }
                        }

                        ZaloFeatureModal::QuickMessages => {
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.zf.quick_msg_keyword)
                                        .hint_text("Từ khóa (ví dụ: chao)")
                                        .desired_width(140.0),
                                );
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.zf.quick_msg_body)
                                        .hint_text("Nội dung tin nhắn nhanh…")
                                        .desired_width(250.0),
                                );
                                let lbl = if self.zf.quick_msg_editing_id.is_some() {
                                    "Lưu"
                                } else {
                                    "Thêm"
                                };
                                if btn_primary(ui, lbl, pal).clicked()
                                    && !self.zf.quick_msg_keyword.trim().is_empty()
                                    && !self.zf.quick_msg_body.trim().is_empty()
                                {
                                    if let Some(tx) = WORKER_TX.get() {
                                        if let Some(id) = self.zf.quick_msg_editing_id {
                                            let _ = tx.send(WorkerCmd::UpdateQuickMessage {
                                                item_id: id,
                                                keyword: self
                                                    .zf
                                                    .quick_msg_keyword
                                                    .trim()
                                                    .to_string(),
                                                message: self.zf.quick_msg_body.trim().to_string(),
                                            });
                                        } else {
                                            let _ = tx.send(WorkerCmd::CreateQuickMessage {
                                                keyword: self
                                                    .zf
                                                    .quick_msg_keyword
                                                    .trim()
                                                    .to_string(),
                                                message: self.zf.quick_msg_body.trim().to_string(),
                                            });
                                        }
                                    }
                                    self.zf.quick_msg_keyword.clear();
                                    self.zf.quick_msg_body.clear();
                                    self.zf.quick_msg_editing_id = None;
                                }
                            });
                            ui.add_space(10.0);
                            let rows = self
                                .zf
                                .p1_data
                                .get("quick_messages")
                                .map(extract_structured_rows)
                                .unwrap_or_default();
                            if rows.is_empty() {
                                ui.label(
                                    RichText::new("Chưa có mẫu tin nhắn nhanh nào.")
                                        .size(12.5)
                                        .color(pal.text_muted),
                                );
                            } else {
                                for row in rows {
                                    let body_text = if row.subtitle.is_empty() {
                                        row.title.clone()
                                    } else {
                                        row.subtitle.clone()
                                    };
                                    egui::Frame::NONE
                                        .fill(pal.bg_input)
                                        .stroke(Stroke::new(1.0_f32, pal.border))
                                        .corner_radius(CornerRadius::same(8))
                                        .inner_margin(Margin::symmetric(10, 6))
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                ui.vertical(|ui| {
                                                    ui.label(
                                                        RichText::new(format!("/{}", row.title))
                                                            .size(12.5)
                                                            .color(pal.primary_hover)
                                                            .strong(),
                                                    );
                                                    ui.label(
                                                        RichText::new(&body_text)
                                                            .size(12.2)
                                                            .color(pal.text_primary),
                                                    );
                                                });
                                                ui.with_layout(
                                                    Layout::right_to_left(Align::Center),
                                                    |ui| {
                                                        if let Ok(item_id) = row.id.parse::<i64>() {
                                                            if btn_danger(ui, "Xóa", pal).clicked()
                                                            {
                                                                if let Some(tx) = WORKER_TX.get() {
                                                                    let _ = tx.send(
                                                                        WorkerCmd::DeleteQuickMessages {
                                                                            item_ids: vec![item_id],
                                                                        },
                                                                    );
                                                                }
                                                            }
                                                            if btn_secondary(ui, "Sửa", pal)
                                                                .clicked()
                                                            {
                                                                self.zf.quick_msg_editing_id =
                                                                    Some(item_id);
                                                                self.zf.quick_msg_keyword =
                                                                    row.title.clone();
                                                                self.zf.quick_msg_body =
                                                                    body_text.clone();
                                                            }
                                                        }
                                                        if btn_primary(ui, "Chèn", pal).clicked() {
                                                            self.input_message = body_text.clone();
                                                            close_now = true;
                                                        }
                                                    },
                                                );
                                            });
                                        });
                                    ui.add_space(4.0);
                                }
                            }
                        }

                        ZaloFeatureModal::ConversationLabels => {
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.zf.label_new_name)
                                        .hint_text("Tên thẻ phân loại mới…")
                                        .desired_width(280.0),
                                );
                                if btn_primary(ui, "Lưu thẻ", pal).clicked()
                                    && !self.zf.label_new_name.trim().is_empty()
                                {
                                    if let Some(tx) = WORKER_TX.get() {
                                        let name = self.zf.label_new_name.trim().to_string();
                                        let _ = tx.send(WorkerCmd::UpdateConversationLabels {
                                            label_data: serde_json::json!([
                                                { "id": 100, "text": name, "color": "#0068FF", "conversations": [] }
                                            ]),
                                            version: 0,
                                        });
                                    }
                                    self.zf.label_new_name.clear();
                                    toast_msg = Some("Đang đồng bộ thẻ phân loại…".to_string());
                                }
                            });
                            ui.add_space(8.0);
                            let rows = self
                                .zf
                                .p1_data
                                .get("conv_labels")
                                .map(extract_structured_rows)
                                .unwrap_or_default();
                            if rows.is_empty() {
                                ui.label(
                                    RichText::new("Chưa có dữ liệu thẻ phân loại hoặc đang tải…")
                                        .size(12.5)
                                        .color(pal.text_muted),
                                );
                            } else {
                                for row in rows {
                                    ui.label(
                                        RichText::new(format!("🏷 {}", row.title))
                                            .size(13.0)
                                            .color(pal.text_primary),
                                    );
                                }
                            }
                        }

                        ZaloFeatureModal::ZaloUtilitiesHub { .. } => {}
                        ZaloFeatureModal::TransferMoney {
                            thread_id,
                            is_group,
                        } => {
                            ui.label(
                                RichText::new("Thêm thẻ / tài khoản ngân hàng mới:")
                                    .size(12.8)
                                    .color(pal.text_primary)
                                    .strong(),
                            );
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.zf.bank_bin_input)
                                        .hint_text("Mã BIN (970436…)")
                                        .desired_width(120.0),
                                );
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.zf.bank_num_input)
                                        .hint_text("Số tài khoản")
                                        .desired_width(150.0),
                                );
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.zf.bank_holder_input)
                                        .hint_text("Chủ tài khoản")
                                        .desired_width(150.0),
                                );
                            });
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                if btn_primary(ui, "Lưu tài khoản NH", pal).clicked()
                                    && !self.zf.bank_bin_input.trim().is_empty()
                                    && !self.zf.bank_num_input.trim().is_empty()
                                {
                                    if let Some(tx) = WORKER_TX.get() {
                                        let _ = tx.send(WorkerCmd::CreateBankAccount {
                                            bin: self.zf.bank_bin_input.trim().to_string(),
                                            bank_number: self.zf.bank_num_input.trim().to_string(),
                                            holder_name: self
                                                .zf
                                                .bank_holder_input
                                                .trim()
                                                .to_string(),
                                        });
                                    }
                                    toast_msg = Some("Đang lưu thẻ ngân hàng…".to_string());
                                }
                                if btn_secondary(ui, "Gửi thẻ nhanh vào chat", pal).clicked()
                                    && !self.zf.bank_bin_input.trim().is_empty()
                                    && !self.zf.bank_num_input.trim().is_empty()
                                {
                                    if let Some(tx) = WORKER_TX.get() {
                                        let _ = tx.send(WorkerCmd::SendBankCard {
                                            dest_uid: thread_id.clone(),
                                            is_group,
                                            bin_bank: self.zf.bank_bin_input.trim().to_string(),
                                            num_acc_bank: self.zf.bank_num_input.trim().to_string(),
                                            name_acc_bank: self
                                                .zf
                                                .bank_holder_input
                                                .trim()
                                                .to_string(),
                                        });
                                    }
                                    toast_msg = Some("Đã gửi thẻ tài khoản vào chat".to_string());
                                    close_now = true;
                                }
                            });
                            ui.add_space(10.0);
                            ui.separator();
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new("Danh sách thẻ đã lưu trên Zalo:")
                                    .size(12.8)
                                    .color(pal.text_primary)
                                    .strong(),
                            );
                            let cards = self
                                .zf
                                .transfer_cards
                                .as_ref()
                                .map(extract_structured_rows)
                                .unwrap_or_default();
                            if cards.is_empty() {
                                ui.label(
                                    RichText::new("Chưa có thẻ ngân hàng nào.")
                                        .size(12.2)
                                        .color(pal.text_muted),
                                );
                            } else {
                                for card in cards {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(format!(
                                                "{} · {}",
                                                card.title, card.subtitle
                                            ))
                                            .size(12.5)
                                            .color(pal.text_primary),
                                        );
                                        if let Ok(acc_id) = card.id.parse::<i64>() {
                                            if btn_danger(ui, "Xóa", pal).clicked() {
                                                if let Some(tx) = WORKER_TX.get() {
                                                    let _ = tx.send(WorkerCmd::DeleteBankAccount {
                                                        account_id: acc_id,
                                                    });
                                                }
                                            }
                                        }
                                    });
                                }
                            }
                        }

                        ZaloFeatureModal::BackupPcMobile => {
                            let total_msgs: usize =
                                self.threads.iter().map(|t| t.messages.len()).sum();
                            ui.label(
                                RichText::new(format!(
                                    "Hiện có {} hội thoại ({total_msgs} tin nhắn đã tải) sẵn sàng đóng gói sao lưu.",
                                    self.threads.len()
                                ))
                                .size(13.0)
                                .color(pal.text_primary),
                            );
                            ui.add_space(8.0);
                            ui.checkbox(
                                &mut self.zf.backup_save_local,
                                "Lưu thêm 1 bản ZIP dự phòng trong thư mục dữ liệu cục bộ",
                            );
                            ui.add_space(10.0);
                            if let Some((chunk, total)) = self.zf.backup_progress {
                                let frac = if total > 0 {
                                    chunk as f32 / total as f32
                                } else {
                                    0.0
                                };
                                ui.add(
                                    egui::ProgressBar::new(frac)
                                        .text(format!("Đang tải lên phân đoạn {chunk}/{total}…")),
                                );
                                ui.add_space(8.0);
                            }
                            if let Some(res) = &self.zf.backup_result {
                                match res {
                                    Ok(sum) => {
                                        ui.label(
                                            RichText::new(format!(
                                                "✅ Hoàn tất! Đã sao lưu {} hội thoại ({} tin nhắn).",
                                                sum.thread_count, sum.message_count
                                            ))
                                            .size(12.8)
                                            .color(pal.accent_online),
                                        );
                                    }
                                    Err(err) => {
                                        ui.label(
                                            RichText::new(format!("❌ Sao lưu thất bại: {err}"))
                                                .size(12.5)
                                                .color(pal.danger_text),
                                        );
                                    }
                                }
                                ui.add_space(8.0);
                            }
                            ui.horizontal(|ui| {
                                if btn_primary(ui, "Bắt đầu sao lưu lên Mobile", pal).clicked() {
                                    self.zf.backup_result = None;
                                    self.zf.backup_progress = Some((0, 1));
                                    if let Some(tx) = WORKER_TX.get() {
                                        let _ = tx.send(WorkerCmd::BackupPcToMobile {
                                            threads: self.threads.clone(),
                                            save_local_copy: self.zf.backup_save_local,
                                        });
                                    }
                                }
                            });
                        }
                    });
            });

        if close_now {
            self.zf.active_modal = None;
        }
        if let Some(msg) = toast_msg {
            self.show_toast(msg);
        }
    }

    fn render_utilities_hub_shell(
        &mut self,
        ui: &mut egui::Ui,
        pal: &ThemePalette,
        tab: UtilitiesHubTab,
        close_now: &mut bool,
        toast_msg: &mut Option<String>,
    ) {
        let tabs: [(UtilitiesHubTab, &str, &str); 6] = [
            (
                UtilitiesHubTab::PrivacySettings,
                lucide::SHIELD_CHECK,
                "Quyền riêng tư",
            ),
            (
                UtilitiesHubTab::BlockedAndAliases,
                lucide::BAN,
                "Chặn & Biệt danh",
            ),
            (
                UtilitiesHubTab::ArchivedAndAutoDelete,
                lucide::FOLDER_OPEN,
                "Lưu trữ & Tự xóa",
            ),
            (
                UtilitiesHubTab::ImportantAndDevices,
                lucide::STAR,
                "Quan trọng & Thiết bị",
            ),
            (
                UtilitiesHubTab::GroupInvAndFriends,
                lucide::USER_PLUS,
                "Lời mời & Bạn bè+",
            ),
            (
                UtilitiesHubTab::LanAndBusiness,
                lucide::STORE,
                "LAN & Business/OA",
            ),
        ];
        let avail_h = ui.available_height();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let menu_w = 228.0;
            ui.allocate_ui_with_layout(
                Vec2::new(menu_w, avail_h),
                Layout::top_down(Align::Min),
                |ui| {
                    egui::Frame::NONE
                        .fill(pal.bg_app)
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::same(8))
                        .show(ui, |ui| {
                            ui.set_min_width(menu_w - 16.0);
                            ui.add_space(10.0);
                            ui.label(
                                RichText::new("Trung tâm tiện ích")
                                    .size(17.0)
                                    .color(pal.text_primary)
                                    .strong(),
                            );
                            ui.add_space(14.0);
                            for (t, icon, lbl) in tabs {
                                if hub_nav_item(ui, pal, icon, lbl, tab == t).clicked() {
                                    if let Some(ZaloFeatureModal::ZaloUtilitiesHub {
                                        tab: ref mut cur,
                                    }) = self.zf.active_modal
                                    {
                                        *cur = t;
                                    }
                                    let cur_tid = self
                                        .threads
                                        .get(self.selected_thread_index)
                                        .map(|th| th.id.clone());
                                    self.zf.fetch_utilities_tab_data(t, cur_tid.as_deref());
                                }
                                ui.add_space(4.0);
                            }
                        });
                },
            );
            ui.add_space(12.0);
            let content_w = ui.available_width().max(200.0);
            ui.allocate_ui_with_layout(
                Vec2::new(content_w, avail_h),
                Layout::top_down(Align::Min),
                |ui| {
                    egui::Frame::NONE
                        .fill(pal.bg_chat_canvas)
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::same(16))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            let active_title = tabs
                                .iter()
                                .find(|(t, _, _)| *t == tab)
                                .map(|(_, _, l)| *l)
                                .unwrap_or("");
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(active_title)
                                        .size(16.0)
                                        .color(pal.text_primary)
                                        .strong(),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    let cbtn = egui::Button::new(
                                        RichText::new(lucide::X)
                                            .size(15.0)
                                            .color(pal.text_secondary),
                                    )
                                    .fill(Color32::TRANSPARENT)
                                    .stroke(Stroke::NONE)
                                    .corner_radius(CornerRadius::same(6))
                                    .min_size(Vec2::splat(28.0));
                                    if ui
                                        .add(cbtn)
                                        .on_hover_cursor(CursorIcon::PointingHand)
                                        .clicked()
                                    {
                                        *close_now = true;
                                    }
                                });
                            });
                            ui.add_space(10.0);
                            let body_h = ui.available_height().max(120.0);
                            egui::ScrollArea::vertical()
                                .id_salt("zalo_hub_content")
                                .auto_shrink([false, false])
                                .max_height(body_h)
                                .show(ui, |ui| {
                                    self.render_utilities_hub_tab(ui, pal, tab, toast_msg);
                                });
                        });
                },
            );
        });
    }

    fn render_utilities_hub_tab(
        &mut self,
        ui: &mut egui::Ui,
        pal: &ThemePalette,
        tab: UtilitiesHubTab,
        toast_msg: &mut Option<String>,
    ) {
        match tab {
            UtilitiesHubTab::PrivacySettings => {
                hub_section(ui, pal, "Thông tin cá nhân", "", |ui| {
                    hub_group(ui, pal, |ui| {
                        hub_toggle_row(
                            ui,
                            pal,
                            &mut self.zf.privacy_show_online,
                            "Hiển thị trạng thái trực tuyến",
                            "Bạn bè thấy bạn đang hoạt động khi đang mở Zalo.",
                        );
                        hub_toggle_row(
                            ui,
                            pal,
                            &mut self.zf.privacy_show_seen,
                            "Hiển thị trạng thái đã xem",
                            "Người gửi biết bạn đã đọc tin nhắn của họ.",
                        );
                        hub_toggle_row(
                            ui,
                            pal,
                            &mut self.zf.privacy_allow_stranger_msg,
                            "Cho phép người lạ nhắn tin",
                            "Nhận tin nhắn từ người chưa kết bạn với bạn.",
                        );
                        hub_toggle_row(
                            ui,
                            pal,
                            &mut self.zf.privacy_allow_stranger_call,
                            "Cho phép người lạ gọi điện",
                            "Nhận cuộc gọi thoại hoặc video từ người chưa kết bạn.",
                        );
                    });
                    ui.horizontal(|ui| {
                        if btn_primary(ui, "Lưu lên máy chủ Zalo", pal).clicked() {
                            if let Some(tx) = WORKER_TX.get() {
                                let _ = tx.send(WorkerCmd::UpdateAccountSettings {
                                    settings: serde_json::json!({
                                        "showOnlineStatus": if self.zf.privacy_show_online { 1 } else { 0 },
                                        "displaySeenStatus": if self.zf.privacy_show_seen { 1 } else { 0 },
                                        "allowStrangerMsg": if self.zf.privacy_allow_stranger_msg { 1 } else { 0 },
                                        "allowStrangerCall": if self.zf.privacy_allow_stranger_call { 1 } else { 0 },
                                    }),
                                });
                            }
                            *toast_msg =
                                Some("Đang đồng bộ quyền riêng tư lên máy chủ…".to_string());
                        }
                        if btn_secondary(ui, "Chế độ sáng/tối Zalo", pal)
                            .on_hover_text("Đồng bộ chế độ sáng/tối của tài khoản với Zalo (mode=1)")
                            .clicked()
                        {
                            if let Some(tx) = WORKER_TX.get() {
                                let _ = tx.send(WorkerCmd::UpdateUserMode { mode: 1 });
                            }
                        }
                    });
                });

                hub_section(
                    ui,
                    pal,
                    "Ngôn ngữ",
                    "Mã ngôn ngữ gửi lên máy chủ Zalo cho tài khoản này (ví dụ: vi, en).",
                    |ui| {
                        hub_group(ui, pal, |ui| {
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.zf.account_lang_input)
                                        .hint_text("vi hoặc en")
                                        .desired_width(180.0),
                                );
                                if btn_secondary(ui, "Cập nhật ngôn ngữ", pal).clicked()
                                    && !self.zf.account_lang_input.trim().is_empty()
                                {
                                    if let Some(tx) = WORKER_TX.get() {
                                        let _ = tx.send(WorkerCmd::UpdateAccountLanguage {
                                            lang: self.zf.account_lang_input.trim().to_string(),
                                        });
                                    }
                                }
                            });
                        });
                    },
                );

                let settings_rows = self
                    .zf
                    .p1_data
                    .get("account_settings")
                    .map(extract_structured_rows)
                    .unwrap_or_default();
                if !settings_rows.is_empty() {
                    hub_section(
                        ui,
                        pal,
                        "Cài đặt trên máy chủ",
                        "Giá trị Zalo đang lưu cho tài khoản của bạn.",
                        |ui| {
                            hub_group(ui, pal, |ui| {
                                for row in &settings_rows {
                                    hub_list_row(
                                        ui,
                                        pal,
                                        &hub_settings_label(&row.title),
                                        "",
                                        |ui| {
                                            ui.label(
                                                RichText::new(hub_settings_value(&row.subtitle))
                                                    .size(13.0)
                                                    .color(pal.text_secondary)
                                                    .strong(),
                                            );
                                        },
                                    );
                                }
                            });
                        },
                    );
                }
            }

            UtilitiesHubTab::BlockedAndAliases => {
                hub_section(
                    ui,
                    pal,
                    "Đặt tên gợi nhớ",
                    "Đặt biệt danh riêng cho một bạn bè để dễ nhận biết trong danh sách.",
                    |ui| {
                        hub_group(ui, pal, |ui| {
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.zf.alias_uid_input)
                                        .hint_text("UID bạn bè")
                                        .desired_width(150.0),
                                );
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.zf.alias_name_input)
                                        .hint_text("Tên gợi nhớ mới")
                                        .desired_width(200.0),
                                );
                                if btn_primary(ui, "Đặt biệt danh", pal).clicked()
                                    && !self.zf.alias_uid_input.trim().is_empty()
                                    && !self.zf.alias_name_input.trim().is_empty()
                                {
                                    if let Some(tx) = WORKER_TX.get() {
                                        let _ = tx.send(WorkerCmd::UpdateAlias {
                                            friend_id: self.zf.alias_uid_input.trim().to_string(),
                                            alias: self.zf.alias_name_input.trim().to_string(),
                                        });
                                    }
                                }
                            });
                        });
                    },
                );

                let blocked = self
                    .zf
                    .blocked_friends
                    .as_ref()
                    .map(extract_structured_rows)
                    .unwrap_or_default();
                hub_section(
                    ui,
                    pal,
                    "Chặn tin nhắn và cuộc gọi",
                    "Tài khoản đã chặn sẽ không nhắn tin hay gọi điện được cho bạn.",
                    |ui| {
                        hub_group(ui, pal, |ui| {
                            if blocked.is_empty() {
                                hub_empty(ui, pal, "Chưa có ai trong danh sách chặn.");
                            } else {
                                for row in &blocked {
                                    let uid = row.id.clone();
                                    hub_list_row(ui, pal, &row.title, &row.id, |ui| {
                                        if !uid.is_empty()
                                            && btn_secondary(ui, "Bỏ chặn", pal).clicked()
                                        {
                                            if let Some(tx) = WORKER_TX.get() {
                                                let _ = tx.send(WorkerCmd::SetBlockFriend {
                                                    uid: uid.clone(),
                                                    block: false,
                                                });
                                            }
                                        }
                                    });
                                }
                            }
                        });
                    },
                );

                let aliases = self
                    .zf
                    .aliases_data
                    .as_ref()
                    .map(extract_structured_rows)
                    .unwrap_or_default();
                hub_section(
                    ui,
                    pal,
                    "Tên gợi nhớ đã đồng bộ",
                    "Biệt danh bạn đã đặt cho bạn bè trên tài khoản này.",
                    |ui| {
                        hub_group(ui, pal, |ui| {
                            if aliases.is_empty() {
                                hub_empty(ui, pal, "Chưa có tên gợi nhớ nào.");
                            } else {
                                for row in &aliases {
                                    let uid = row.id.clone();
                                    hub_list_row(ui, pal, &row.title, &row.id, |ui| {
                                        if !uid.is_empty() && btn_danger(ui, "Gỡ", pal).clicked() {
                                            if let Some(tx) = WORKER_TX.get() {
                                                let _ = tx.send(WorkerCmd::RemoveAlias {
                                                    friend_id: uid.clone(),
                                                });
                                            }
                                        }
                                    });
                                }
                            }
                        });
                    },
                );
            }

            UtilitiesHubTab::ArchivedAndAutoDelete => {
                match self.threads.get(self.selected_thread_index).cloned() {
                    Some(t) => {
                        hub_section(
                            ui,
                            pal,
                            &format!("Hội thoại: {}", t.name),
                            "Tự xóa tin nhắn cũ và lưu trữ hội thoại này trên máy chủ Zalo.",
                            |ui| {
                                hub_group(ui, pal, |ui| {
                                    ui.label(
                                        RichText::new("Tự xóa tin nhắn sau:")
                                            .size(14.0)
                                            .color(pal.text_primary),
                                    );
                                    ui.add_space(6.0);
                                    ui.horizontal_wrapped(|ui| {
                                        for (ttl, lbl) in [
                                            (0, "Tắt tự xóa"),
                                            (86_400, "1 ngày"),
                                            (604_800, "7 ngày"),
                                            (2_592_000, "30 ngày"),
                                        ] {
                                            let resp = if self.zf.auto_delete_ttl_secs == ttl {
                                                btn_primary(ui, lbl, pal)
                                            } else {
                                                btn_secondary(ui, lbl, pal)
                                            };
                                            if resp.clicked() {
                                                self.zf.auto_delete_ttl_secs = ttl;
                                                if let Some(tx) = WORKER_TX.get() {
                                                    let _ = tx.send(
                                                        WorkerCmd::UpdateAutoDeleteConversation {
                                                            thread_id: t.id.clone(),
                                                            is_group: t.is_group,
                                                            ttl_seconds: ttl,
                                                        },
                                                    );
                                                }
                                            }
                                        }
                                    });
                                    ui.add_space(12.0);
                                    ui.horizontal_wrapped(|ui| {
                                        if btn_secondary(ui, "Lưu trữ hội thoại này", pal)
                                            .clicked()
                                        {
                                            if let Some(tx) = WORKER_TX.get() {
                                                let _ = tx.send(WorkerCmd::UpdateArchivedChats {
                                                    ids: vec![t.id.clone()],
                                                    version: 0,
                                                    action_type: 1,
                                                });
                                            }
                                        }
                                        if btn_secondary(ui, "Bỏ lưu trữ hội thoại này", pal)
                                            .clicked()
                                        {
                                            if let Some(tx) = WORKER_TX.get() {
                                                let _ = tx.send(WorkerCmd::UpdateArchivedChats {
                                                    ids: vec![t.id.clone()],
                                                    version: 0,
                                                    action_type: 0,
                                                });
                                            }
                                        }
                                    });
                                });
                            },
                        );
                    }
                    None => {
                        hub_section(
                            ui,
                            pal,
                            "Hội thoại hiện tại",
                            "Tự xóa tin nhắn cũ và lưu trữ hội thoại trên máy chủ Zalo.",
                            |ui| {
                                hub_group(ui, pal, |ui| {
                                    hub_empty(ui, pal, "Chưa chọn hội thoại nào.");
                                });
                            },
                        );
                    }
                }

                let archived = self
                    .zf
                    .p1_data
                    .get("archived_chats")
                    .map(extract_structured_rows)
                    .unwrap_or_default();
                hub_section(
                    ui,
                    pal,
                    "Đã lưu trữ trên máy chủ",
                    "Các hội thoại bạn đã lưu trữ trên tài khoản Zalo này.",
                    |ui| {
                        hub_group(ui, pal, |ui| {
                            if archived.is_empty() {
                                hub_empty(ui, pal, "Không có hội thoại nào đang lưu trữ.");
                            } else {
                                for row in &archived {
                                    hub_list_row(ui, pal, &row.title, &row.subtitle, |_ui| {});
                                }
                            }
                        });
                    },
                );
            }

            UtilitiesHubTab::ImportantAndDevices => {
                let devices = self
                    .zf
                    .p1_data
                    .get("linked_devices")
                    .map(extract_structured_rows)
                    .unwrap_or_default();
                hub_section(
                    ui,
                    pal,
                    "Thiết bị đã đăng nhập",
                    "Các thiết bị đang đăng nhập tài khoản Zalo của bạn.",
                    |ui| {
                        hub_group(ui, pal, |ui| {
                            if devices.is_empty() {
                                hub_empty(ui, pal, "Chưa tải được danh sách thiết bị.");
                            } else {
                                for row in &devices {
                                    hub_list_row(ui, pal, &row.title, &row.subtitle, |_ui| {});
                                }
                            }
                        });
                    },
                );

                let important = self
                    .zf
                    .p1_data
                    .get("important_msgs")
                    .map(extract_structured_rows)
                    .unwrap_or_default();
                hub_section(
                    ui,
                    pal,
                    "Tin nhắn quan trọng",
                    "Tin nhắn bạn đã đánh dấu quan trọng với ngôi sao.",
                    |ui| {
                        hub_group(ui, pal, |ui| {
                            if important.is_empty() {
                                hub_empty(ui, pal, "Chưa có tin nhắn đánh dấu quan trọng.");
                            } else {
                                for row in &important {
                                    hub_list_row(ui, pal, &row.title, &row.subtitle, |_ui| {});
                                }
                            }
                        });
                    },
                );

                if btn_secondary(ui, "Sao lưu tin nhắn PC → Mobile…", pal)
                    .on_hover_text("Đồng bộ / sao lưu tin nhắn từ máy tính lên điện thoại")
                    .clicked()
                {
                    self.zf.open_backup_pc_mobile();
                }
            }

            UtilitiesHubTab::GroupInvAndFriends => {
                let invs = self
                    .zf
                    .p1_data
                    .get("group_inv_box")
                    .map(extract_structured_rows)
                    .unwrap_or_default();
                hub_section(
                    ui,
                    pal,
                    "Lời mời vào nhóm",
                    "Các lời mời tham gia nhóm đang chờ bạn xử lý.",
                    |ui| {
                        hub_group(ui, pal, |ui| {
                            if invs.is_empty() {
                                hub_empty(ui, pal, "Không có lời mời nhóm nào.");
                            } else {
                                for row in &invs {
                                    let gid = row.id.clone();
                                    hub_list_row(ui, pal, &row.title, &row.subtitle, |ui| {
                                        if !gid.is_empty()
                                            && btn_primary(ui, "Tham gia", pal).clicked()
                                        {
                                            if let Some(tx) = WORKER_TX.get() {
                                                let _ = tx.send(WorkerCmd::JoinGroupFromInvBox {
                                                    group_id: gid.clone(),
                                                });
                                            }
                                        }
                                        if !gid.is_empty()
                                            && btn_secondary(ui, "Xoá lời mời", pal).clicked()
                                        {
                                            if let Some(tx) = WORKER_TX.get() {
                                                let _ = tx.send(WorkerCmd::DeleteGroupInvitations {
                                                    group_ids: vec![gid.clone()],
                                                    block: false,
                                                });
                                            }
                                        }
                                    });
                                }
                            }
                        });
                    },
                );

                for (key, title_lbl, desc_lbl) in [
                    (
                        "requested_friends",
                        "Lời mời kết bạn đã gửi",
                        "Các lời mời kết bạn bạn đã gửi và đang chờ phản hồi.",
                    ),
                    (
                        "recommended_friends",
                        "Gợi ý kết bạn",
                        "Những người Zalo gợi ý bạn có thể quen biết.",
                    ),
                    (
                        "close_friends",
                        "Bạn bè thân thiết",
                        "Danh sách bạn thân bạn đã đánh dấu trên Zalo.",
                    ),
                ] {
                    let rows = self
                        .zf
                        .p1_data
                        .get(key)
                        .map(extract_structured_rows)
                        .unwrap_or_default();
                    hub_section(ui, pal, title_lbl, desc_lbl, |ui| {
                        hub_group(ui, pal, |ui| {
                            if rows.is_empty() {
                                hub_empty(ui, pal, "Danh sách trống.");
                            } else {
                                for row in rows.iter().take(15) {
                                    let uid = row.id.clone();
                                    let rsrc = row.src;
                                    let rtyp = row.typ;
                                    let subtitle = if row.subtitle.is_empty() && !row.id.is_empty() {
                                        format!("UID: {}", row.id)
                                    } else {
                                        row.subtitle.clone()
                                    };
                                    hub_list_row(ui, pal, &row.title, &subtitle, |ui| {
                                        if key == "recommended_friends" && !uid.is_empty() {
                                            if btn_secondary(ui, "Xoá gợi ý", pal).clicked() {
                                                if let Some(tx) = WORKER_TX.get() {
                                                    let _ = tx.send(WorkerCmd::RemoveRecommendedFriend {
                                                        uid: uid.clone(),
                                                        src: rsrc,
                                                        typ: Some(rtyp),
                                                    });
                                                }
                                            }
                                        }
                                        if key == "close_friends" && !uid.is_empty() {
                                            if btn_secondary(ui, "Gỡ bạn thân", pal).clicked() {
                                                if let Some(tx) = WORKER_TX.get() {
                                                    let _ = tx.send(WorkerCmd::UpdateCloseFriend {
                                                        uid: uid.clone(),
                                                        action: 0,
                                                    });
                                                }
                                            }
                                        }
                                    });
                                }
                            }
                        });
                    });
                }
            }

            UtilitiesHubTab::LanAndBusiness => {
                for (key, title_lbl, desc_lbl) in [
                    (
                        "lan_friends",
                        "Chia sẻ file qua LAN",
                        "Bạn bè khả dụng để gửi và nhận file trực tiếp cùng mạng LAN.",
                    ),
                    (
                        "catalogs",
                        "Zalo Business · Danh mục sản phẩm",
                        "Prodcatalog của tài khoản Business, nếu đã kích hoạt.",
                    ),
                    (
                        "business_autoreplies",
                        "Zalo Business · Trả lời tự động",
                        "Các mẫu trả lời tự động của tài khoản Business.",
                    ),
                ] {
                    let rows = self
                        .zf
                        .p1_data
                        .get(key)
                        .map(extract_structured_rows)
                        .unwrap_or_default();
                    hub_section(ui, pal, title_lbl, desc_lbl, |ui| {
                        hub_group(ui, pal, |ui| {
                            if rows.is_empty() {
                                hub_empty(
                                    ui,
                                    pal,
                                    "Không có dữ liệu hoặc tài khoản chưa kích hoạt Business.",
                                );
                            } else {
                                for row in rows.iter().take(20) {
                                    hub_list_row(ui, pal, &row.title, &row.subtitle, |_ui| {});
                                }
                            }
                        });
                    });
                }
            }
        }
    }

}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn extract_structured_rows_parses_arrays_without_raw_json() {
        let payload = json!({
            "data": {
                "items": [
                    { "id": "101", "keyword": "chao", "message": "Xin chào bạn!" },
                    { "deviceId": "dev-1", "deviceName": "Windows PC", "os": "Windows 11" }
                ]
            }
        });
        let rows = extract_structured_rows(&payload);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].id, "101");
        assert_eq!(rows[0].title, "chao");
        assert_eq!(rows[0].subtitle, "Xin chào bạn!");
        assert_eq!(rows[1].id, "dev-1");
        assert_eq!(rows[1].title, "Windows PC");
        assert_eq!(rows[1].subtitle, "Windows 11");
    }

    #[test]
    fn extract_rows_inv_box_shape() {
        let payload = json!({
            "data": {
                "hasMore": true,
                "total": 1,
                "invitations": [{ "grid": "12345", "gname": "Nhóm A" }]
            }
        });
        let rows = extract_structured_rows(&payload);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, "12345");
        assert_eq!(rows[0].title, "Nhóm A");
        let empty = json!({
            "data": { "hasMore": false, "total": 0, "invitations": [] }
        });
        assert!(extract_structured_rows(&empty).is_empty());
    }

    #[test]
    fn extract_rows_recomm_items_shape() {
        let payload = json!({
            "data": {
                "expiredDuration": 43200,
                "recommItems": [{
                    "recommSrc": 7,
                    "recommType": 2,
                    "dataInfo": {
                        "userId": "42",
                        "displayName": "Nguyễn A",
                        "recommInfo": { "message": "hi" }
                    }
                }]
            }
        });
        let rows = extract_structured_rows(&payload);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, "42");
        assert_eq!(rows[0].title, "Nguyễn A");
        assert_eq!(rows[0].subtitle, "hi");
        assert_eq!(rows[0].src, 7);
        assert_eq!(rows[0].typ, 2);
    }

    #[test]
    fn extract_rows_requested_friends_map_shape() {
        let payload = json!({
            "data": {
                "42": {
                    "userId": "42",
                    "displayName": "Trần B",
                    "fReqInfo": { "message": "Xin chào", "src": 91, "time": 1795455554 }
                }
            }
        });
        let rows = extract_structured_rows(&payload);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, "42");
        assert_eq!(rows[0].title, "Trần B");
        assert_eq!(rows[0].subtitle, "Xin chào");
    }

    #[test]
    fn modal_hub_open_helpers_transition_cleanly() {
        let mut hub = ZaloFeatureHub::default();

        hub.group_name_input = "Old Group".to_string();
        hub.selected_uids.insert("u1".to_string());
        hub.open_create_group();
        assert!(matches!(hub.active_modal, Some(ZaloFeatureModal::CreateGroup)));
        assert!(hub.group_name_input.is_empty());
        assert!(hub.selected_uids.is_empty());

        hub.open_group_manage("g123".to_string(), "Team Alpha".to_string());
        assert!(matches!(
            hub.active_modal,
            Some(ZaloFeatureModal::GroupManage {
                ref group_id,
                ref group_name,
                tab: GroupManageTab::OverviewAndLink
            }) if group_id == "g123" && group_name == "Team Alpha"
        ));

        hub.open_create_poll("g123".to_string(), "Team Alpha".to_string());
        assert!(matches!(
            hub.active_modal,
            Some(ZaloFeatureModal::CreatePoll { ref group_id, .. }) if group_id == "g123"
        ));
        assert_eq!(hub.poll_options.len(), 3);

        hub.open_contact_card("u99".to_string(), false);
        assert!(matches!(
            hub.active_modal,
            Some(ZaloFeatureModal::SendContactCard { ref thread_id, is_group: false }) if thread_id == "u99"
        ));

        hub.open_send_location("g123".to_string(), true);
        assert!(matches!(
            hub.active_modal,
            Some(ZaloFeatureModal::SendLocation { ref thread_id, is_group: true }) if thread_id == "g123"
        ));
        assert!(!hub.loc_name.is_empty());

        hub.open_e2ee_info("u99".to_string(), false, "Bạn bè".to_string());
        assert!(matches!(
            hub.active_modal,
            Some(ZaloFeatureModal::E2eeInfo { ref thread_id, .. }) if thread_id == "u99"
        ));

        hub.open_media_store("g123".to_string(), "Team Alpha".to_string(), 1);
        assert!(matches!(
            hub.active_modal,
            Some(ZaloFeatureModal::MediaStore { media_type: 1, .. })
        ));

        hub.open_quick_messages();
        assert!(matches!(
            hub.active_modal,
            Some(ZaloFeatureModal::QuickMessages)
        ));

        hub.open_conversation_labels();
        assert!(matches!(
            hub.active_modal,
            Some(ZaloFeatureModal::ConversationLabels)
        ));

        hub.open_utilities_hub(UtilitiesHubTab::LanAndBusiness);
        assert!(matches!(
            hub.active_modal,
            Some(ZaloFeatureModal::ZaloUtilitiesHub {
                tab: UtilitiesHubTab::LanAndBusiness
            })
        ));

        hub.open_transfer_money("u99".to_string(), false);
        assert!(matches!(
            hub.active_modal,
            Some(ZaloFeatureModal::TransferMoney { ref thread_id, is_group: false }) if thread_id == "u99"
        ));

        hub.open_backup_pc_mobile();
        assert!(matches!(
            hub.active_modal,
            Some(ZaloFeatureModal::BackupPcMobile)
        ));

        let link_json = json!({ "data": { "link": "https://zalo.me/g/abc123" } });
        assert_eq!(
            extract_group_link_str(&link_json).as_deref(),
            Some("https://zalo.me/g/abc123")
        );
    }

    #[test]
    fn quick_shortcut_expansion_and_matches() {
        let rows: Vec<(String, String)> = vec![
            ("chao".to_string(), "Chào anh/chị!".to_string()),
            ("camon".to_string(), "Cảm ơn anh/chị nhiều!".to_string()),
            ("hop".to_string(), "Hẹn gặp lại sau nhé".to_string()),
        ];

        assert_eq!(
            expand_quick_shortcut("/chao", &rows).as_deref(),
            Some("Chào anh/chị!")
        );
        assert_eq!(
            expand_quick_shortcut("  /CAMON  ", &rows).as_deref(),
            Some("Cảm ơn anh/chị nhiều!")
        );
        assert_eq!(expand_quick_shortcut("/chao them chu", &rows), None);
        assert_eq!(expand_quick_shortcut("/khongco", &rows), None);
        assert_eq!(expand_quick_shortcut("chao", &rows), None);
        assert_eq!(expand_quick_shortcut("/", &rows), None);

        let m = quick_shortcut_matches("c", &rows);
        assert_eq!(m.len(), 2);
        let m2 = quick_shortcut_matches("cha", &rows);
        assert_eq!(m2.len(), 1);
        assert_eq!(m2[0].0, "chao");
        assert!(quick_shortcut_matches("xyz", &rows).is_empty());
    }
}
