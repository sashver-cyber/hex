//! Output › Cleanup: Clean up what I say's switch, and a note under its card
//! saying why it can't run when it can't.

use rune::{El, TextEdit, row, text};
use rune_kit::TextInput;

use super::super::Ui;
use super::super::controls::{
    ButtonKind, DESCRIPTION, METRICS, Paint, button, disabled_row_switch, icon_row,
    icon_toggle_row, nested, segmented, setting_row, toggle_row,
};
use super::super::icons::ERASER;
use super::section;
use crate::desktop::i18n::{tr, tr_fill};

/// Why Clean up what I say can't run on any dictation with these settings,
/// or `None` when it can.
///
/// The tagger reads only English. An English language (the dictation's, or
/// a mode's own) reaches it; so does Auto on a model that reports the
/// language it heard, for the dictations it heard as English.
fn blocked_reason(settings: &crate::app_settings::AppSettings) -> Option<String> {
    if crate::app_settings::clean_up_supported_for_settings(settings) {
        return None;
    }
    let language = settings.transcription.language.trim();
    Some(
        if language.eq_ignore_ascii_case(crate::transcription::models::AUTO_LANGUAGE) {
            tr("Your model doesn't say which language it heard. Set Language to English to use it")
                .to_owned()
        } else {
            tr_fill(
                "Only works in English. Your language is {}",
                crate::transcription::models::language_name(language),
            )
        },
    )
}

/// On-device English cleanup tagger: removes disfluencies and formats spoken
/// numbers, emails, and links; anyone who wants verbatim output can switch it
/// off here.
///
/// When it can't run on any dictation, the switch shows off and is disabled
/// (the saved value stays). Explain the unavailable switch even when its
/// saved value is off.
pub(super) fn clean_up_what_i_say(ui: &Ui, p: Paint) -> El {
    let on = ui.settings.clean_up_what_i_say;
    let title = tr("Clean up what I say");
    let description = tr("Removes ums and repeats, and writes numbers, emails, and links as text");
    let Some(reason) = blocked_reason(&ui.settings) else {
        let toggle = icon_toggle_row(
            p,
            "clean-up-what-i-say",
            &ERASER,
            title,
            description,
            on,
            |ui: &mut Ui| {
                let on = !ui.settings.clean_up_what_i_say;
                ui.update(|settings| settings.clean_up_what_i_say = on);
            },
        );
        let mut rows = vec![toggle];
        let show_llm = ui.settings.llm_cleanup.enabled
            || crate::dictation::ru_cleanup::applies_to(&ui.settings.transcription.language);
        if show_llm {
            let llm_on = ui.settings.llm_cleanup.enabled;
            let llm_desc = format!(
                "Локальная LLM ({}, от {} слов) — делает текст точнее и короче с fallback на Уровень 1",
                crate::net::host(&ui.settings.llm_cleanup.base_url),
                ui.settings.llm_cleanup.min_words
            );
            rows.push(toggle_row(
                p,
                "llm-cleanup-enabled",
                "Умная очистка (LLM)",
                llm_desc.as_str(),
                llm_on,
                |ui: &mut Ui| {
                    let next = !ui.settings.llm_cleanup.enabled;
                    ui.update(|settings| settings.llm_cleanup.enabled = next);
                    if next && ui.output.llm_draft.base_url.text.is_empty() {
                        ui.output.llm_draft =
                            super::LlmCleanupDraft::from_settings(&ui.settings.llm_cleanup);
                    }
                },
            ));
            if llm_on {
                use crate::app_settings::LlmCleanupMode;
                let selected = match ui.settings.llm_cleanup.mode {
                    LlmCleanupMode::Clean => 0,
                    LlmCleanupMode::Concise => 1,
                };
                let picker = segmented(
                    p,
                    "llm-cleanup-mode",
                    "Режим LLM-очистки",
                    &["Аккуратно", "Точнее и короче"],
                    selected,
                    |ui: &mut Ui, index| {
                        let mode = if index == 0 {
                            LlmCleanupMode::Clean
                        } else {
                            LlmCleanupMode::Concise
                        };
                        ui.update(|settings| settings.llm_cleanup.mode = mode);
                    },
                );
                rows.push(nested(setting_row(
                    p,
                    "llm-cleanup-mode-row",
                    "Режим переформулировки",
                    Some("«Точнее и короче» сжимает длинные фразы и убирает воду, сохраняя смысл"),
                    picker,
                )));

                let url_field = TextInput::new(&ui.output.llm_draft.base_url)
                    .placeholder("http://192.168.1.100:8080/v1")
                    .width(Some(260.0))
                    .on_edit(|ui: &mut Ui| {
                        ui.output.llm_draft.saved = false;
                        &mut ui.output.llm_draft.base_url
                    })
                    .build(p.k)
                    .key("llm-cleanup-base-url");
                rows.push(nested(setting_row(
                    p,
                    "llm-cleanup-base-url-row",
                    "Endpoint (Base URL)",
                    Some("OpenAI-совместимый адрес локального сервера в сети или облачного API"),
                    url_field,
                )));

                let model_field = TextInput::new(&ui.output.llm_draft.model)
                    .placeholder("qwen2.5-3b-instruct")
                    .width(Some(220.0))
                    .on_edit(|ui: &mut Ui| {
                        ui.output.llm_draft.saved = false;
                        &mut ui.output.llm_draft.model
                    })
                    .build(p.k)
                    .key("llm-cleanup-model");
                rows.push(nested(setting_row(
                    p,
                    "llm-cleanup-model-row",
                    "Модель",
                    Some("Имя модели, которое передаётся в /chat/completions"),
                    model_field,
                )));

                let key_field = TextInput::new(&ui.output.llm_draft.api_key)
                    .placeholder("необязательно для локального сервера")
                    .width(Some(220.0))
                    .on_edit(|ui: &mut Ui| {
                        ui.output.llm_draft.saved = false;
                        &mut ui.output.llm_draft.api_key
                    })
                    .build(p.k)
                    .key("llm-cleanup-api-key");
                rows.push(nested(setting_row(
                    p,
                    "llm-cleanup-api-key-row",
                    "API-ключ",
                    Some("Оставь пустым для локального сервера или ключа из env (GEMINI_API_KEY)"),
                    key_field,
                )));

                let timeout_field = TextInput::new(&ui.output.llm_draft.timeout_ms)
                    .placeholder("3000")
                    .width(Some(80.0))
                    .on_edit(|ui: &mut Ui| {
                        ui.output.llm_draft.saved = false;
                        &mut ui.output.llm_draft.timeout_ms
                    })
                    .build(p.k)
                    .key("llm-cleanup-timeout-ms");
                let min_words_field = TextInput::new(&ui.output.llm_draft.min_words)
                    .placeholder("8")
                    .width(Some(60.0))
                    .on_edit(|ui: &mut Ui| {
                        ui.output.llm_draft.saved = false;
                        &mut ui.output.llm_draft.min_words
                    })
                    .build(p.k)
                    .key("llm-cleanup-min-words");
                let timing_controls = row()
                    .key("llm-cleanup-timing")
                    .gap(8.0)
                    .center_y()
                    .child(
                        text("мс")
                            .key("ms-label")
                            .font(DESCRIPTION)
                            .color(p.muted()),
                    )
                    .child(timeout_field)
                    .child(
                        text("от слов")
                            .key("words-label")
                            .font(DESCRIPTION)
                            .color(p.muted()),
                    )
                    .child(min_words_field);
                rows.push(nested(setting_row(
                    p,
                    "llm-cleanup-timing-row",
                    "Таймаут и порог слов",
                    Some("Фразы короче порога вставляются мгновенно без LLM (0 = всегда)"),
                    timing_controls,
                )));

                let save_label = if ui.output.llm_draft.saved {
                    "Сохранено"
                } else {
                    "Сохранить"
                };
                let actions = row()
                    .key("llm-cleanup-actions")
                    .gap(8.0)
                    .center_y()
                    .child(button(
                        p,
                        "llm-cleanup-preset-local",
                        "Локальный",
                        ButtonKind::Secondary,
                        |ui: &mut Ui, _| {
                            ui.output.llm_draft.base_url =
                                TextEdit::new("http://127.0.0.1:8080/v1".to_owned());
                            ui.output.llm_draft.saved = false;
                        },
                    ))
                    .child(button(
                        p,
                        "llm-cleanup-preset-gemini",
                        "Gemini API",
                        ButtonKind::Secondary,
                        |ui: &mut Ui, _| {
                            ui.output.llm_draft.base_url = TextEdit::new(
                                "https://generativelanguage.googleapis.com/v1beta/openai"
                                    .to_owned(),
                            );
                            ui.output.llm_draft.model =
                                TextEdit::new("gemini-2.5-flash-lite".to_owned());
                            ui.output.llm_draft.saved = false;
                        },
                    ))
                    .child(button(
                        p,
                        "llm-cleanup-save",
                        save_label,
                        ButtonKind::Primary,
                        |ui: &mut Ui, _| {
                            let base_url = ui.output.llm_draft.base_url.text.trim().to_owned();
                            let model = ui.output.llm_draft.model.text.trim().to_owned();
                            let api_key_raw = ui.output.llm_draft.api_key.text.trim();
                            let api_key = (!api_key_raw.is_empty()).then(|| api_key_raw.to_owned());
                            let timeout_ms = ui
                                .output
                                .llm_draft
                                .timeout_ms
                                .text
                                .trim()
                                .parse::<u64>()
                                .ok()
                                .map(|v| v.clamp(100, 60_000));
                            let min_words = ui
                                .output
                                .llm_draft
                                .min_words
                                .text
                                .trim()
                                .parse::<u32>()
                                .ok()
                                .map(|v| v.min(100));
                            ui.update(|settings| {
                                settings.llm_cleanup.base_url = base_url.clone();
                                settings.llm_cleanup.model = model.clone();
                                settings.llm_cleanup.api_key = api_key.clone();
                                if let Some(t) = timeout_ms {
                                    settings.llm_cleanup.timeout_ms = t;
                                }
                                if let Some(w) = min_words {
                                    settings.llm_cleanup.min_words = w;
                                }
                            });
                            ui.output.llm_draft.timeout_ms =
                                TextEdit::new(ui.settings.llm_cleanup.timeout_ms.to_string());
                            ui.output.llm_draft.min_words =
                                TextEdit::new(ui.settings.llm_cleanup.min_words.to_string());
                            ui.output.llm_draft.saved = true;
                        },
                    ));
                rows.push(nested(setting_row(
                    p,
                    "llm-cleanup-save-row",
                    "Применить настройки",
                    Some("Применяется сразу без перезапуска Hex"),
                    actions,
                )));
            }
        }
        return section(p, "clean-up-output", tr("Cleanup"), rows);
    };
    let switch = disabled_row_switch(p);
    let blocked = icon_row(
        p,
        "clean-up-what-i-say",
        &ERASER,
        title,
        Some(description),
        switch,
    )
    .description(format!("{description}. {reason}"))
    .role("switch")
    .checked(false)
    .disabled(true);
    section(p, "clean-up-output", tr("Cleanup"), vec![blocked]).child(
        row()
            .key("clean-up-blocked")
            .pl(METRICS.row_px + METRICS.icon_lead)
            .pr(METRICS.row_px)
            .child(
                text(reason)
                    .key("copy")
                    .font(DESCRIPTION)
                    .color(p.muted())
                    .wrap()
                    .grow(1.0)
                    .a11y_hidden(),
            ),
    )
}
