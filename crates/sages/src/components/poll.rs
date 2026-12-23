use std::cell::Cell;
use std::rc::Rc;

use repose_core::prelude::*;
use repose_core::{FontWeight, Sp};
use repose_material::Icon;
use repose_material::material3::{
    Button, ButtonConfig, ButtonDefaults, ModalBottomSheet, OutlinedTextField,
    OutlinedTextFieldConfig, SheetState, Switch, SwitchConfig, TextButton,
};
use repose_ui::scroll::{ScrollArea, remember_scroll_state};
use repose_ui::*;

use sages_core::{MessageEvent, PollData, PollKind};

use crate::components::core::ripple_clickable;
use crate::components::scheduled;
use crate::l10n;
use crate::store::{Command, Store};
use crate::symbols::Symbols;

#[derive(Clone)]
pub enum PollEditor {
    Create,
    Edit(MessageEvent),
}

pub fn poll_editor_sheet(store: Rc<Store>, room_id: &str) -> View {
    let state = remember_with_key("room:poll-editor", || SheetState::new(Dp(360.0)));
    let schedule_open = remember_with_key("poll:editor:schedule-open", || signal(false));
    let editor = store.poll_editor.get();
    let was_open = remember_with_key("poll:editor:was-open", || Cell::new(false));
    let session = remember_with_key("poll:editor:session", || Cell::new(0u64));
    let editor_open = editor.is_some();
    if editor_open && !was_open.replace(true) {
        session.set(session.get() + 1);
    } else if !editor_open {
        was_open.set(false);
    }
    let session = session.get();
    if schedule_open.get() {
        return editor.map_or_else(
            || Box(Modifier::new()),
            |editor| poll_editor_body(store, room_id, editor, session),
        );
    }
    super::sheets::sync_sheet_request(&state, editor.is_some(), || store.poll_editor.set(None));
    let content = editor.map_or_else(
        || Box(Modifier::new()),
        |editor| poll_editor_body(store, room_id, editor, session),
    );
    ModalBottomSheet(state, Modifier::new(), content, Default::default())
}

fn poll_editor_body(store: Rc<Store>, room_id: &str, editor: PollEditor, session: u64) -> View {
    let schedule_store = store.clone();
    let event = match &editor {
        PollEditor::Edit(event) => Some(event),
        PollEditor::Create => None,
    };
    let initial = event.and_then(|event| event.poll_data.as_ref());
    let draft_id = event.map(|event| event.item_id.as_str()).unwrap_or("new");
    let question = remember_with_key(format!("poll:{draft_id}:{session}:question"), || {
        signal(
            initial
                .map(|poll| poll.question.clone())
                .unwrap_or_default(),
        )
    });
    let answers = remember_with_key(format!("poll:{draft_id}:{session}:answers"), || {
        signal(
            initial
                .map(|poll| {
                    poll.options
                        .iter()
                        .map(|option| option.text.clone())
                        .collect()
                })
                .unwrap_or_else(|| vec![String::new(), String::new()]),
        )
    });
    let multiple = remember_with_key(format!("poll:{draft_id}:{session}:multiple"), || {
        signal(initial.is_some_and(|poll| poll.max_selections > 1))
    });
    let request = remember_with_key(
        format!("poll:{draft_id}:{session}:submit"),
        crate::request::Request::<()>::new,
    );
    if let Some(result) = request.take() {
        match result {
            Ok(_) => {
                if event.is_some() {
                    crate::app::show_snackbar(l10n::text("poll_edited"));
                }
                store.poll_editor.set(None);
            }
            Err(_) => crate::app::show_snackbar(l10n::text(if event.is_some() {
                "could_not_save_the_poll_try_again"
            } else {
                "could_not_create_the_poll_try_again"
            })),
        }
    }
    let pending = request.pending();
    let editing = event.is_some();
    let submit_label = if editing { "save_poll" } else { "create_poll" };
    let title = if editing { "edit_poll" } else { "create_poll" };
    let th = theme();
    let mut fields = vec![
        OutlinedTextField(
            Modifier::new().fill_max_width(),
            question.get(),
            {
                let question = question.clone();
                move |value| question.set(value)
            },
            OutlinedTextFieldConfig {
                label: Some(l10n::text("question")),
                placeholder: Some(l10n::text("ask_something")),
                single_line: false,
                max_lines: 3,
                leading_icon: Some(Icon(Symbols::bar_chart).size(Sp(24.0))),
                ..Default::default()
            },
        ),
        Text(l10n::text("options_minimum_2"))
            .type_style(th.typography.title_small)
            .font_weight(FontWeight::MEDIUM),
    ];
    let snapshot = answers.get();
    let focus: Vec<_> = (0..snapshot.len())
        .map(|index| {
            remember_with_key(
                format!("poll:{session}:answer-focus:{index}"),
                FocusRequester::new,
            )
        })
        .collect();
    for (index, answer) in snapshot.iter().enumerate() {
        let change = answers.clone();
        let remove = answers.clone();
        fields.push(
            Row(Modifier::new()
                .fill_max_width()
                .align_items(AlignItems::CENTER))
            .child((
                OutlinedTextField(
                    Modifier::new()
                        .weight(1.0)
                        .focus_requester(focus[index].as_ref().clone()),
                    answer.clone(),
                    move |value| {
                        let mut items = change.get();
                        if let Some(item) = items.get_mut(index) {
                            *item = value;
                            change.set(items);
                        }
                    },
                    OutlinedTextFieldConfig {
                        label: Some(l10n::text_with(
                            "option_number",
                            &[&(index + 1).to_string()],
                        )),
                        single_line: true,
                        keyboard_options: repose_core::KeyboardOptions {
                            ime_action: if index + 1 == snapshot.len() {
                                repose_core::ImeAction::Done
                            } else {
                                repose_core::ImeAction::Next
                            },
                            ..repose_core::KeyboardOptions::DEFAULT
                        },
                        keyboard_actions: Some(
                            focus
                                .get(index + 1)
                                .cloned()
                                .map_or_else(super::core::finish_editing, super::core::next_field),
                        ),
                        ..Default::default()
                    },
                ),
                (snapshot.len() > 2)
                    .then(|| {
                        crate::components::core::icon_button(Symbols::close, move || {
                            let mut items = remove.get();
                            if items.len() > 2 && index < items.len() {
                                items.remove(index);
                                remove.set(items);
                            }
                        })
                    })
                    .unwrap_or_else(|| Box(Modifier::new())),
            )),
        );
    }
    if snapshot.len() < 10 {
        let answers = answers.clone();
        fields.push(TextButton(
            Modifier::new().fill_max_width(),
            move || {
                let mut items = answers.get();
                if items.len() < 10 {
                    items.push(String::new());
                    answers.set(items);
                }
            },
            ButtonConfig {
                content_padding: Some(ButtonDefaults::TEXT_BUTTON_ICON_CONTENT_PADDING),
                ..Default::default()
            },
            || {
                Row(Modifier::new()
                    .gap(ButtonDefaults::ICON_SPACING)
                    .align_items(AlignItems::CENTER))
                .child((
                    Icon(Symbols::add).size(Sp(18.0)),
                    Text(l10n::text("add_option")).single_line(),
                ))
            },
        ));
    }
    fields.push(
        Row(Modifier::new()
            .fill_max_width()
            .align_items(AlignItems::CENTER)
            .justify_content(JustifyContent::SPACE_BETWEEN))
        .child((
            Text(l10n::text("allow_multiple_answers")).type_style(th.typography.body_medium),
            Switch(
                multiple.get(),
                {
                    let multiple = multiple.clone();
                    move |checked| multiple.set(checked)
                },
                SwitchConfig::default(),
            ),
        )),
    );
    let form = ScrollArea(
        Modifier::new().fill_max_width().max_height(Dp(250.0)),
        remember_scroll_state(format!("poll:{draft_id}:scroll")),
        Column(Modifier::new().fill_max_width().gap(Dp(8.0))).with_children(fields),
    );
    let answer_text = snapshot
        .into_iter()
        .map(|answer| answer.trim().to_owned())
        .filter(|answer| !answer.is_empty())
        .collect::<Vec<_>>();
    let question = question.get().trim().to_owned();
    let enabled = !pending && !question.is_empty() && answer_text.len() >= 2;
    let definition = sages_core::PollDefinition {
        question,
        max_selections: if multiple.get() {
            answer_text.len() as u32
        } else {
            1
        },
        answers: answer_text,
        kind: initial.map_or(PollKind::Disclosed, |poll| poll.kind),
    };
    let schedule_definition = definition.clone();
    let close = store.clone();
    let cancel = store.clone();
    let submit = {
        let room_id = room_id.to_owned();
        let event_id = event.map(|event| event.event_id.clone());
        move || {
            if !enabled {
                return;
            }
            let (room_id, definition, event_id) =
                (room_id.clone(), definition.clone(), event_id.clone());
            request.start(&store, move |client| async move {
                if let Some(event_id) = event_id {
                    client.edit_poll(room_id, event_id, definition).await
                } else {
                    client
                        .send_poll_start(room_id, definition)
                        .await
                        .map(|_| ())
                }
            });
        }
    };
    let schedule_state =
        remember_with_key(format!("poll:{draft_id}:schedule-sheet"), SheetState::modal);
    let schedule_open = remember_with_key("poll:editor:schedule-open", || signal(false));
    if !schedule_state.is_visible() && schedule_open.get() {
        schedule_open.set(false);
    }
    let open_schedule = {
        let (state, schedule_open) = (schedule_state.clone(), schedule_open.clone());
        move || {
            schedule_open.set(true);
            state.show();
        }
    };
    let schedule_overlay = if editing || !schedule_open.get() {
        Space(Modifier::new())
    } else {
        scheduled::poll_schedule_overlay(
            &schedule_store,
            room_id,
            schedule_state,
            &schedule_definition,
        )
    };
    if schedule_open.get() {
        return schedule_overlay;
    }
    Column(
        Modifier::new()
            .fill_max_width()
            .padding(Dp(16.0))
            .gap(Dp(12.0)),
    )
    .child((
        schedule_overlay,
        Row(Modifier::new()
            .fill_max_width()
            .align_items(AlignItems::CENTER)
            .justify_content(JustifyContent::SPACE_BETWEEN))
        .child((
            Text(l10n::text(title))
                .type_style(th.typography.title_large)
                .font_weight(FontWeight::BOLD),
            crate::components::core::icon_button(Symbols::close, move || {
                close.poll_editor.set(None)
            }),
        )),
        form,
        Row(Modifier::new()
            .fill_max_width()
            .gap(Dp(8.0))
            .justify_content(JustifyContent::FLEX_END))
        .child((
            TextButton(
                Modifier::new(),
                move || cancel.poll_editor.set(None),
                Default::default(),
                || Text(l10n::text("cancel")),
            ),
            Button(
                Modifier::new(),
                submit,
                ButtonConfig {
                    enabled,
                    on_long_click: if editing {
                        None
                    } else {
                        Some(Rc::new(open_schedule) as Rc<dyn Fn()>)
                    },
                    ..Default::default()
                },
                move || {
                    let mut items = vec![Text(l10n::text(submit_label)).single_line()];
                    if !editing {
                        items.insert(0, Icon(Symbols::send_filled).size(Sp(18.0)));
                    }
                    Row(Modifier::new()
                        .gap(ButtonDefaults::ICON_SPACING)
                        .align_items(AlignItems::CENTER))
                    .with_children(items)
                },
            ),
        )),
    ))
}

pub fn poll_bubble(store: Rc<Store>, event: &MessageEvent, poll: &PollData, is_mine: bool) -> View {
    let th = theme();
    let content = if is_mine {
        th.on_primary_container
    } else {
        th.on_surface_variant
    };
    let accent = if is_mine { th.primary } else { th.secondary };
    let winner = th.tertiary;
    let faint = content.with_alpha_f32(0.6);
    let show_results = poll.is_ended || poll.kind == PollKind::Disclosed;

    let mut header: Vec<View> = Vec::new();
    if poll.is_ended {
        header.push(Icon(Symbols::trophy).size(Sp(16.0)).color(winner));
        header.push(Space(Modifier::new().width(Dp(6.0))));
    }
    header.push(
        Text(poll.question.clone())
            .type_style(th.typography.title_small)
            .font_weight(FontWeight(600))
            .color(content)
            .modifier(Modifier::new().weight(1.0)),
    );

    let mut children: Vec<View> = Vec::new();
    children.push(Row(Modifier::new().align_items(AlignItems::CENTER)).with_children(header));

    if poll.is_ended {
        children.push(
            Text(l10n::text("poll_ended"))
                .type_style(th.typography.label_small)
                .color(winner)
                .modifier(Modifier::new().padding_values(repose_core::PaddingValues {
                    top: Dp(2.0),
                    ..Default::default()
                })),
        );
    } else if poll.kind == PollKind::Undisclosed {
        children.push(
            Text(l10n::text("results_hidden_until_ended"))
                .type_style(th.typography.label_small)
                .color(faint)
                .modifier(Modifier::new().padding_values(repose_core::PaddingValues {
                    top: Dp(2.0),
                    ..Default::default()
                })),
        );
    }

    if poll.max_selections > 1 && !poll.is_ended {
        children.push(
            Text(l10n::text_with(
                "select_up_to",
                &[poll.max_selections.to_string().as_str()],
            ))
            .type_style(th.typography.label_small)
            .color(faint)
            .modifier(Modifier::new().padding_values(repose_core::PaddingValues {
                top: Dp(2.0),
                ..Default::default()
            })),
        );
    }

    children.push(Space(Modifier::new().height(Dp(10.0))));

    for (index, option) in poll.options.iter().enumerate() {
        children.push(poll_option(
            store.clone(),
            event,
            poll,
            option,
            show_results,
            is_mine,
            content,
            accent,
            winner,
            faint,
        ));
        if index + 1 < poll.options.len() {
            children.push(Space(Modifier::new().height(Dp(6.0))));
        }
    }

    children.push(Space(Modifier::new().height(Dp(8.0))));

    let votes_text = l10n::text_count("poll_vote_count", poll.total_votes as u64);
    let mut footer: Vec<View> = vec![
        Text(votes_text)
            .type_style(th.typography.label_small)
            .color(content.with_alpha_f32(0.7)),
    ];
    if is_mine && !poll.is_ended {
        let room_id = event.room_id.clone();
        let end_event_id = event.event_id.clone();
        let schedule_store = store.clone();
        let schedule_room = room_id.clone();
        let schedule_id = end_event_id.clone();
        footer.push(
            Text(l10n::text("end_poll"))
                .type_style(th.typography.label_small)
                .font_weight(FontWeight(500))
                .color(th.error)
                .modifier(scheduled::send_later_click(
                    ripple_clickable(th.on_primary_container)
                        .clip_rounded(Dp(4.0))
                        .padding_values(repose_core::PaddingValues {
                            left: Dp(6.0),
                            right: Dp(6.0),
                            top: Dp(2.0),
                            bottom: Dp(2.0),
                        }),
                    move || {
                        let _ = store.commands.send(Command::EndPoll {
                            room_id: room_id.clone(),
                            event_id: end_event_id.clone(),
                        });
                    },
                    move || {
                        scheduled::schedule_action(
                            &schedule_store,
                            &schedule_room,
                            &schedule_id,
                            scheduled::MessageAction::EndPoll,
                        )
                    },
                )),
        );
    }
    children.push(
        Row(Modifier::new()
            .fill_max_width()
            .align_items(AlignItems::CENTER)
            .justify_content(JustifyContent::SPACE_BETWEEN))
        .with_children(footer),
    );

    Column(Modifier::new().min_width(Dp(220.0)).max_width(Dp(300.0))).with_children(children)
}

fn poll_option(
    store: Rc<Store>,
    event: &MessageEvent,
    poll: &PollData,
    option: &sages_core::PollOption,
    show_results: bool,
    is_mine: bool,
    content: Color,
    accent: Color,
    winner: Color,
    faint: Color,
) -> View {
    let fainter = content.with_alpha_f32(0.3);
    let total = poll.total_votes as f32;
    let pct = if total > 0.0 {
        option.votes as f32 / total
    } else {
        0.0
    };
    let rounded = (pct * 100.0) as u32;

    let border = if option.is_winner {
        winner.with_alpha_f32(0.7)
    } else if option.is_selected {
        accent.with_alpha_f32(0.7)
    } else {
        fainter
    };

    let bar_color = if option.is_winner {
        winner.with_alpha_f32(0.25)
    } else {
        accent.with_alpha_f32(0.2)
    };

    let icon = if option.is_selected {
        Symbols::check_circle
    } else {
        Symbols::circle
    };
    let icon_color = if option.is_winner {
        winner
    } else if option.is_selected {
        accent
    } else {
        content.with_alpha_f32(0.5)
    };

    let room_id = event.room_id.clone();
    let poll_event_id = event.event_id.clone();
    let option_id = option.id.clone();
    let poll_ended = poll.is_ended;
    let max_selections = poll.max_selections;
    let at_max = max_selections > 1
        && !poll.my_selections.contains(&option.id)
        && poll.my_selections.len() >= max_selections as usize;
    let selections: Vec<String> = if poll.max_selections > 1 {
        let mut next = poll.my_selections.clone();
        if let Some(pos) = next.iter().position(|id| id == &option.id) {
            next.remove(pos);
        } else if next.len() < poll.max_selections as usize {
            next.push(option.id.clone());
        }
        next
    } else {
        vec![option.id.clone()]
    };

    let animated_pct = repose_ui::anim::animate_f32(
        format!("poll:{poll_event_id}:{}", option.id),
        if show_results {
            pct.clamp(0.0, 1.0)
        } else {
            0.0
        },
        repose_core::AnimationSpec::tween(
            std::time::Duration::from_millis(300),
            Easing::Custom(repose_core::animation::CubicBezier::new(0.4, 0.0, 0.2, 1.0)),
        ),
    );
    let mut layers: Vec<View> = Vec::new();
    if show_results && pct > 0.0 {
        layers.push(
            Row(Modifier::new().fill_max_size()).child(Box(Modifier::new()
                .fill_max_height()
                .fill_max_width_frac(animated_pct)
                .background(bar_color))),
        );
    }

    let mut row: Vec<View> = vec![
        Icon(icon).size(Sp(18.0)).color(icon_color),
        Text(option.text.clone())
            .type_style(theme().typography.body_small)
            .font_weight(if option.is_selected || option.is_winner {
                FontWeight(500)
            } else {
                FontWeight(400)
            })
            .color(content)
            .max_lines(1)
            .overflow_ellipsize()
            .modifier(Modifier::new().weight(1.0)),
    ];
    if show_results {
        row.push(
            Text(format!("{rounded}%"))
                .type_style(theme().typography.label_small)
                .font_weight(FontWeight(600))
                .color(if option.is_winner { winner } else { accent }),
        );
    }
    layers.push(
        Row(Modifier::new()
            .fill_max_size()
            .padding_values(repose_core::PaddingValues {
                left: Dp(10.0),
                right: Dp(10.0),
                top: Dp(0.0),
                bottom: Dp(0.0),
            })
            .align_items(AlignItems::CENTER)
            .gap(Dp(8.0)))
        .with_children(row),
    );

    let modifier = if poll_ended {
        Modifier::new()
    } else {
        let th = theme();
        let schedule_store = store.clone();
        let schedule_room = room_id.clone();
        let schedule_id = poll_event_id.clone();
        scheduled::send_later_click(
            ripple_clickable(if is_mine {
                th.on_primary_container
            } else {
                th.on_surface
            }),
            move || {
                if at_max {
                    crate::app::show_snackbar(l10n::text_with(
                        "max_selections_options",
                        &[&max_selections.to_string()],
                    ));
                    return;
                }
                let _ = store.commands.send(Command::VotePoll {
                    room_id: room_id.clone(),
                    event_id: poll_event_id.clone(),
                    answers: selections.clone(),
                });
            },
            move || {
                scheduled::schedule_action(
                    &schedule_store,
                    &schedule_room,
                    &schedule_id,
                    scheduled::MessageAction::Vote(option_id.clone()),
                )
            },
        )
    };
    ZStack(
        modifier
            .fill_max_width()
            .height(Dp(42.0))
            .clip_rounded(Dp(8.0))
            .background(content.with_alpha_f32(0.06))
            .border(Dp(1.0), border, Dp(8.0)),
    )
    .with_children(layers)
}
