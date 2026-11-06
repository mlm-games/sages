use std::rc::Rc;

use repose_core::prelude::*;
use repose_core::{FontWeight, Sp};
use repose_material::Icon;
use repose_ui::*;

use mages_core::{MessageEvent, PollData, PollKind};

use crate::l10n;
use crate::store::{Command, Store};
use crate::symbols::Symbols;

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
        header.push(Icon(Symbols::workspace_premium).size(Sp(16.0)).color(winner));
        header.push(Space(Modifier::new().width(Dp(6.0))));
    }
    header.push(
        Text(poll.question.clone())
            .size(Sp(14.0))
            .font_weight(FontWeight(600))
            .color(content)
            .modifier(Modifier::new().weight(1.0)),
    );

    let mut children: Vec<View> = Vec::new();
    children.push(Row(Modifier::new().align_items(AlignItems::CENTER)).with_children(header));

    if poll.is_ended {
        children.push(
            Text(l10n::text("poll_ended"))
                .size(Sp(11.0))
                .color(winner)
                .modifier(Modifier::new().padding(Dp(2.0))),
        );
    } else if poll.kind == PollKind::Undisclosed {
        children.push(
            Text(l10n::text("results_hidden_until_ended"))
                .size(Sp(11.0))
                .color(faint)
                .modifier(Modifier::new().padding(Dp(2.0))),
        );
    }

    if poll.max_selections > 1 && !poll.is_ended {
        children.push(
            Text(l10n::text_with("select_up_to", &[poll.max_selections.to_string().as_str()]))
                .size(Sp(11.0))
                .color(faint)
                .modifier(Modifier::new().padding(Dp(2.0))),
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
        Text(votes_text).size(Sp(11.0)).color(faint),
    ];
    if is_mine && !poll.is_ended {
        let room_id = event.room_id.clone();
        let end_event_id = event.event_id.clone();
        footer.push(
            Text(l10n::text("end_poll"))
                .size(Sp(11.0))
                .font_weight(FontWeight(600))
                .color(th.error)
                .modifier(
                    Modifier::new()
                        .clip_rounded(Dp(4.0))
                        .padding_values(repose_core::PaddingValues {
                            left: Dp(6.0),
                            right: Dp(6.0),
                            top: Dp(2.0),
                            bottom: Dp(2.0),
                        })
                        .on_click(move || {
                            let _ = store.commands.send(Command::EndPoll {
                                room_id: room_id.clone(),
                                event_id: end_event_id.clone(),
                            });
                        }),
                ),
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
    option: &mages_core::PollOption,
    show_results: bool,
    is_mine: bool,
    content: Color,
    accent: Color,
    winner: Color,
    faint: Color,
) -> View {
    let fainter = content.with_alpha_f32(0.3);
    let total = poll.total_votes as f32;
    let pct = if total > 0.0 { option.votes as f32 / total } else { 0.0 };
    let rounded = (pct * 100.0).round() as u32;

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

    let mut layers: Vec<View> = Vec::new();
    if show_results && pct > 0.0 {
        layers.push(
            Box(Modifier::new()
                .fill_max_height()
                .fill_max_width_frac(pct)
                .background(bar_color)
                .clip_rounded(Dp(8.0))),
        );
    }

    let mut row: Vec<View> = vec![
        Icon(icon).size(Sp(18.0)).color(icon_color),
        Text(option.text.clone())
            .size(Sp(14.0))
            .font_weight(if option.is_selected || option.is_winner {
                FontWeight(600)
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
                .size(Sp(11.0))
                .font_weight(FontWeight(700))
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

    ZStack(Modifier::new()
        .fill_max_width()
        .height(Dp(42.0))
        .clip_rounded(Dp(8.0))
        .background(content.with_alpha_f32(0.06))
        .border(Dp(1.0), border, Dp(8.0))
        .on_click(move || {
            if poll_ended {
                return;
            }
            let _ = store.commands.send(Command::VotePoll {
                room_id: room_id.clone(),
                event_id: poll_event_id.clone(),
                answers: selections.clone(),
            });
        }))
    .with_children(layers)
}
