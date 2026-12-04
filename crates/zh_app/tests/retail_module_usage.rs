//! Which behavior modules the retail `ThingTemplate`s list that the port cannot build, with how
//! many templates use each. Skips without the retail files. Run it with `--nocapture` to read the
//! table; it feeds the ranking in `docs/UNPORTED_INVENTORY.md`.

use std::collections::BTreeMap;

use zh_app::campaign::{CampaignManager, Difficulty};
use zh_app::retail::Retail;
use zh_logic::modules::module::ModuleType;

#[test]
fn the_retail_templates_list_these_modules_without_a_port() {
    let Ok(retail) = Retail::open() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    let loader = retail.loader();
    let mut m = CampaignManager::new(&loader.stores.client.campaigns);
    m.set_campaign("usa");
    let map = m.current_map();
    let app = retail
        .start_mission(&map, Difficulty::Normal, None, 800, 600, false)
        .unwrap();
    let sim = &app.logic.session.state.sim;
    let rules = &sim.rules;
    // module name -> (reason, templates, example template)
    let mut missing: BTreeMap<String, (&'static str, u32, String)> = BTreeMap::new();
    let mut total_templates = 0u32;
    let mut all_modules: BTreeMap<String, u32> = BTreeMap::new();
    for template in rules.thing_factory.templates_in_first_order() {
        total_templates += 1;
        for nugget in template.get_behavior_module_info().nuggets() {
            *all_modules.entry(nugget.name.clone()).or_default() += 1;
            let descriptor = rules
                .module_registry
                .find_descriptor(&nugget.name, ModuleType::Behavior);
            let reason = match descriptor {
                None => "not registered",
                Some(d) if d.create_module.is_none() => "module not ported",
                Some(_) if rules.module_data_store.get(nugget.data_id).is_none() => {
                    "no module data"
                }
                Some(_) => continue,
            };
            let e = missing.entry(nugget.name.clone()).or_insert((
                reason,
                0,
                template.get_name().to_owned(),
            ));
            e.1 += 1;
        }
    }
    eprintln!(
        "{total_templates} templates, {} distinct behavior modules, {} without a port",
        all_modules.len(),
        missing.len()
    );
    let mut rows: Vec<_> = missing.iter().collect();
    rows.sort_by(|a, b| b.1 .1.cmp(&a.1 .1).then(a.0.cmp(b.0)));
    for (name, (reason, count, example)) in rows {
        eprintln!("MODULE {name} | {reason} | {count} templates | e.g. {example}");
    }
}
