//! Fluix Researcher (`ae2:fluix_researcher`) custom AI goal (`ChargerPoiGoal`) and 5-tier
//! `MerchantOffer` catalog (`villager_fluix.rs`).

use horizon_client::merchant::{ItemCost, MerchantOffer, Trader};
use horizon_client::mod_api::{Cx, Goal, Mob, RegisterGoalsEvent};

use crate::acl_interop::domain_stack_to_horizon_stack;
use crate::domain::acl::engine::DimensionId;
use crate::domain::machines_world::fluix_researcher_trades;
use crate::domain::world_state::universe_lock;

const GOAL_MOVE_FLAG: u8 = 1;

/// AI Goal steering `ae2:fluix_researcher` villagers toward nearby Chargers and Mysterious Cubes.
#[derive(Clone, Debug, Default)]
pub struct ChargerPoiGoal {
    target: Option<[f64; 3]>,
}

impl Goal for ChargerPoiGoal {
    fn flags(&self) -> u8 {
        GOAL_MOVE_FLAG
    }

    fn can_use(&mut self, m: &mut Mob, _cx: &mut Cx) -> bool {
        let Ok(guard) = universe_lock().try_read() else {
            return false;
        };
        let Some(ds) = guard.dim(&DimensionId::overworld()) else {
            return false;
        };

        let mx = m.position.x;
        let my = m.position.y;
        let mz = m.position.z;

        let best = ds
            .chargers
            .keys()
            .chain(ds.meteorite_centers.iter())
            .map(|p| [f64::from(p.x) + 0.5, f64::from(p.y), f64::from(p.z) + 0.5])
            .filter_map(|p| {
                let dx = p[0] - mx;
                let dy = p[1] - my;
                let dz = p[2] - mz;
                let d2 = dx * dx + dy * dy + dz * dz;
                if (2.25..=1024.0).contains(&d2) {
                    Some((d2, p))
                } else {
                    None
                }
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, p)| p);

        self.target = best;
        self.target.is_some()
    }

    fn can_continue(&mut self, m: &mut Mob, _cx: &mut Cx) -> bool {
        let Some(target) = self.target else {
            return false;
        };
        let dx = target[0] - m.position.x;
        let dy = target[1] - m.position.y;
        let dz = target[2] - m.position.z;
        let d2 = dx * dx + dy * dy + dz * dz;
        d2 > 2.0 && d2 < 1024.0 && !m.ai.nav.is_done()
    }

    fn start(&mut self, m: &mut Mob, cx: &mut Cx) {
        if let Some(target) = self.target {
            let _ = m.nav_move_to(cx.w, target, 0.75);
        }
    }

    fn tick(&mut self, m: &mut Mob, cx: &mut Cx) {
        if let Some(target) = self.target
            && (m.ai.nav.is_done() || m.age.is_multiple_of(20))
        {
            let _ = m.nav_move_to(cx.w, target, 0.75);
        }
    }

    fn box_clone(&self) -> Box<dyn Goal> {
        Box::new(self.clone())
    }
}

pub fn build_fluix_researcher_trader() -> Trader {
    let offers = fluix_researcher_trades()
        .into_iter()
        .map(|offer| MerchantOffer {
            base_cost_a: ItemCost {
                stack: domain_stack_to_horizon_stack(&offer.cost_a),
            },
            cost_b: offer.cost_b.as_ref().map(|b| ItemCost {
                stack: domain_stack_to_horizon_stack(b),
            }),
            result: domain_stack_to_horizon_stack(&offer.result),
            uses: 0,
            max_uses: offer.max_uses as i32,
            reward_exp: true,
            special_price_diff: 0,
            demand: 0,
            price_multiplier: 0.05,
            xp: i32::from(offer.level) * 5,
        })
        .collect();

    Trader {
        xp: 0,
        offers,
        last_restock: 0,
        restocks_today: 0,
        check_day: 0,
        unset: false,
    }
}

pub fn on_register_goals(event: &mut RegisterGoalsEvent<'_>) {
    if event.mob.kind.id != "ae2:fluix_researcher" {
        return;
    }
    event.mob.ai.goals.add(3, ChargerPoiGoal::default());
    if event.mob.extra.trade.is_none() {
        event.mob.extra.trade = Some(Box::new(build_fluix_researcher_trader()));
    }
}
