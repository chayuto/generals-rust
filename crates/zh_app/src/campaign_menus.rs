//! The screens of the campaigns: the Generals Challenge select screen, the mission briefing and
//! the campaign half of the score screen.
//!
//! - `ChallengeMenu.cpp` (`vendor/GeneralsX/Core/GameEngine/Source/GameClient/GUI/GUICallbacks/
//!   Menus/ChallengeMenu.cpp`): twelve general buttons (`GeneralPosition0..11`, a check box each,
//!   enabled when the persona `StartsEnabled`), the bio of the chosen one, Play and Back. Play
//!   sets the general's campaign (`setGeneralCampaign`) and starts its first match.
//! - `SinglePlayerLoadScreen::init` (`LoadScreen.cpp`): the objective lines and the location of
//!   the mission, from the game text, while the map loads. Here the screen stays up until the
//!   player clicks or presses a key, or [`BRIEFING_SECONDS`] pass, because the map loads in no
//!   time compared with the reference's.
//! - `ScoreScreen.cpp` `finishSinglePlayerInit`: after a won mission the continue button reads
//!   `GUI:SaveAndContinue` (the mission is saved), after the last `GUI:EndCampaign`, after a loss
//!   `GUI:Retry`.
//!
//! Not done: the intro movie of a mission (a still or nothing shows where it plays), the
//! typed-out objective lines and bio, the portraits and medallions, the sounds, the challenge
//! load screen, the unlocking of generals after a win. The score screen shows the challenge win
//! and loss page (`ScoreScreen.cpp` `displayChallengeWinLoss`): the general's portrait, header and
//! remarks, without the sound.

use zh_assets::client_ini::game::GeneralPersona;
use zh_client_core::gadget::{Handled, Msg, GBM_SELECTED, GWM_INPUT_FOCUS};
use zh_client_core::window::{LayoutId, WinId, WindowManager};

use crate::shell_menus::{short, Cmd, Host, ShellData, ShellEvent};

pub const CHALLENGE: &str = "ChallengeMenu.wnd";
pub const BRIEFING: &str = "SinglePlayerLoadScreen.wnd";
/// How long a briefing waits for a click.
pub const BRIEFING_SECONDS: f32 = 6.0;

/// One of the twelve generals: the persona and the player template it plays as.
#[derive(Debug, Clone, Default)]
pub struct GeneralInfo {
    pub persona: GeneralPersona,
    /// `ThePlayerTemplateStore->getTemplateNumByName(persona.getPlayerTemplateName())`.
    pub template: i32,
}

/// What a briefing shows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Briefing {
    /// The objective lines in the game text's words (empty lines left out).
    pub objectives: Vec<String>,
    pub location: String,
}

/// What the score screen shows of the campaign.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ScoreCampaign {
    pub victorious: bool,
    /// The campaign has no mission after this one.
    pub finished: bool,
    /// A challenge mission: the general it was played against, by index into
    /// `ShellData::generals` (`TheChallengeGenerals->getGeneralByGeneralName` of the mission's
    /// `GeneralName`), for the win and loss page.
    pub general: Option<usize>,
}

/// The statics of `ChallengeMenu.cpp`.
#[derive(Debug, Default)]
pub struct ChallengeMenu {
    /// `lastButtonIndex`.
    pub last: Option<usize>,
    /// `isAutoSelecting`: a check box was toggled by the menu itself.
    pub auto: bool,
    pub layout: Option<LayoutId>,
}

fn general_window(i: usize) -> String {
    format!("{CHALLENGE}:GeneralPosition{i}")
}

/// `ChallengeMenuInit`: the generals that start enabled are shown, the rest hidden; the bio and
/// Play wait for a choice.
pub fn challenge_init(h: &mut Host, mgr: &mut WindowManager, layout: LayoutId) {
    h.menus.challenge = ChallengeMenu {
        layout: Some(layout),
        ..ChallengeMenu::default()
    };
    for i in 0..h.data.generals.len() {
        let on = h.data.generals[i].persona.starts_enabled != 0;
        if let Some(w) = h.find(mgr, &general_window(i)) {
            mgr.win_enable(w, on);
            mgr.win_hide(w, !on);
        }
    }
    h.hide(mgr, &format!("{CHALLENGE}:ButtonPlay"), true);
    h.hide(mgr, &format!("{CHALLENGE}:GeneralsBioParent"), true);
    mgr.layout_hide(layout, false);
    mgr.layout_bring_forward(layout);
}

/// `setGeneralBio`: the four lines of the chosen general.
fn set_bio(h: &mut Host, mgr: &mut WindowManager, i: usize) {
    let p = h.data.generals[i].persona.clone();
    h.hide(mgr, &format!("{CHALLENGE}:GeneralsBioParent"), false);
    for (entry, label) in [
        ("BioNameEntry", &p.str_bio_name),
        ("BioDOBEntry", &p.str_bio_rank),
        ("BioBirthplaceEntry", &p.str_bio_branch),
        ("BioStrategyEntry", &p.str_bio_strategy),
    ] {
        let text = h.data.text.text(label);
        h.set_text_of(mgr, &format!("{CHALLENGE}:{entry}"), &text);
    }
}

/// `setGeneralCampaign`: the campaign of the general, played as its player template.
pub fn set_general_campaign(h: &mut Host, i: usize) -> bool {
    let Some(g) = h.data.generals.get(i) else {
        return false;
    };
    let (campaign, template) = (g.persona.str_campaign.clone(), g.template);
    h.data.campaign.set_campaign(&campaign);
    h.data.campaign.challenge_template = template;
    h.data.campaign.current_campaign().is_some()
}

/// `ChallengeMenuSystem`.
pub fn challenge_system(
    h: &mut Host,
    mgr: &mut WindowManager,
    _win: WinId,
    msg: &mut Msg,
) -> Handled {
    match msg.msg {
        GWM_INPUT_FOCUS => {
            if msg.d1 != 0 {
                msg.d2 = 1;
            }
            Handled::Handled
        }
        GBM_SELECTED => {
            let Some(from) = msg.from else {
                return Handled::Handled;
            };
            let id = short(mgr, from);
            if h.menus.challenge.auto {
                h.menus.challenge.auto = false;
                return Handled::Handled;
            }
            if let Some(i) = id
                .strip_prefix("GeneralPosition")
                .and_then(|n| n.parse::<usize>().ok())
                .filter(|&i| i < h.data.generals.len())
            {
                if let Some(last) = h.menus.challenge.last {
                    if last != i {
                        if let Some(w) = h.find(mgr, &general_window(last)) {
                            h.menus.challenge.auto = true;
                            mgr.check_box_toggle(h, w);
                        }
                    }
                }
                set_bio(h, mgr, i);
                h.menus.challenge.last = Some(i);
                h.hide(mgr, &format!("{CHALLENGE}:ButtonPlay"), false);
            } else if id == "ButtonPlay" {
                if let Some(i) = h.menus.challenge.last {
                    if set_general_campaign(h, i) {
                        h.cmds.push(Cmd::Event(ShellEvent::StartCampaign));
                    }
                }
            } else if id == "ButtonBack" {
                h.cmds.push(Cmd::Pop);
            }
            Handled::Handled
        }
        _ => Handled::Ignored,
    }
}

/// `SinglePlayerLoadScreen::init`'s text: the objective lines and the location.
pub fn briefing_init(h: &mut Host, mgr: &mut WindowManager, layout: LayoutId) {
    let b = h.data.briefing.clone().unwrap_or_default();
    for i in 0..5 {
        let text = b.objectives.get(i).cloned().unwrap_or_default();
        h.set_text_of(mgr, &format!("{BRIEFING}:StaticTextLine{i}"), &text);
    }
    h.set_text_of(mgr, &format!("{BRIEFING}:StaticTextCameoText3"), &b.location);
    h.hide(mgr, &format!("{BRIEFING}:ObjectivesWin"), false);
    h.hide(mgr, &format!("{BRIEFING}:StaticTextCameoText3"), false);
    mgr.layout_hide(layout, false);
    mgr.layout_bring_forward(layout);
}

/// The briefing of the current mission, from the game text.
pub fn briefing_of(data: &ShellData) -> Briefing {
    let Some(m) = data.campaign.current_mission() else {
        return Briefing::default();
    };
    let lines = [
        &m.objective_line_0,
        &m.objective_line_1,
        &m.objective_line_2,
        &m.objective_line_3,
        &m.objective_line_4,
    ];
    let mut objectives: Vec<String> = lines
        .iter()
        .filter(|l| !l.is_empty())
        .map(|l| data.text.text(l))
        .collect();
    let mut location = data.text.text(&m.location_name_label);
    // The retail missions carry no objective lines (the intro movie tells them, and movies are
    // not played): the screen names the campaign and the mission instead.
    if objectives.is_empty() {
        let campaign = data.campaign.current_campaign();
        let name = campaign.map_or_else(String::new, |c| data.text.text(&c.campaign_name_label));
        let number = data.campaign.current_mission_number() + 1;
        let total = campaign.map_or(0, |c| c.missions.len());
        objectives.push(format!("{name}: mission {number} of {total}"));
    }
    if location.is_empty() {
        location = m.map_name.rsplit(['\\', '/']).next().unwrap_or("").to_owned();
    }
    Briefing {
        objectives,
        location,
    }
}
