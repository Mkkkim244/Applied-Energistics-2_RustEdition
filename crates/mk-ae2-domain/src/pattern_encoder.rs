//! All 4 AE2 pattern formats (`Crafting`, `Processing`, `SmithingTable`, `Stonecutting`),
//! `PatternEncodingTerminalState`, `PatternAccessTerminalState`, and `mk_acl::automation::PatternBatch`
//! conversion (`pattern_encoder.rs`).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use super::acl::automation::{PatternBatch, PatternInput};
use super::acl::engine::Identifier;
use super::acl::resource::Quantity;
use super::grid_graph::GridNodeId;
use super::storage_cells::AeKey;

/// Unique identifier for an encoded pattern.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PatternId(pub u64);

/// Single ingredient requirement in an [`EncodedPattern`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PatternSlotSpec {
    pub primary: AeKey,
    #[serde(default)]
    pub substitutes: Vec<AeKey>,
    pub amount: u128,
    #[serde(default)]
    pub catalyst: bool,
    /// Optional leftover container item produced when consumed (e.g. water bucket -> empty bucket).
    #[serde(default)]
    pub remaining_byproduct: Option<(AeKey, u128)>,
}

impl PatternSlotSpec {
    pub fn exact(primary: AeKey, amount: u128) -> Self {
        Self {
            primary,
            substitutes: Vec::new(),
            amount,
            catalyst: false,
            remaining_byproduct: None,
        }
    }

    pub fn with_substitutes(primary: AeKey, substitutes: Vec<AeKey>, amount: u128) -> Self {
        Self {
            primary,
            substitutes,
            amount,
            catalyst: false,
            remaining_byproduct: None,
        }
    }

    pub fn catalyst(primary: AeKey, amount: u128) -> Self {
        Self {
            primary,
            substitutes: Vec::new(),
            amount,
            catalyst: true,
            remaining_byproduct: None,
        }
    }
}

/// Canonical 4 AE2 Encoded Pattern modalities.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PatternKind {
    Crafting {
        grid_3x3: [Option<AeKey>; 9],
        allow_substitutes: bool,
        allow_fluid_substitutes: bool,
    },
    Processing,
    SmithingTable {
        template: AeKey,
        base: AeKey,
        addition: AeKey,
        allow_substitutes: bool,
    },
    Stonecutting {
        input: AeKey,
        allow_substitutes: bool,
    },
}

/// Encoded blank pattern stored in a Molecular Assembler or Pattern Provider.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EncodedPattern {
    pub id: PatternId,
    pub recipe_id: Identifier,
    pub kind: PatternKind,
    pub inputs: Vec<PatternSlotSpec>,
    pub outputs: Vec<(AeKey, u128)>,
    pub allow_substitutes: bool,
}

impl EncodedPattern {
    #[allow(clippy::too_many_arguments)]
    pub fn encode_crafting(
        id: PatternId,
        recipe_id: Identifier,
        grid_3x3: [Option<AeKey>; 9],
        output: AeKey,
        output_count: u128,
        allow_substitutes: bool,
        allow_fluid_substitutes: bool,
        substitutes_map: &BTreeMap<AeKey, Vec<AeKey>>,
        byproducts: &BTreeMap<AeKey, (AeKey, u128)>,
    ) -> Result<Self, &'static str> {
        if output_count == 0 {
            return Err("crafting output count must be non-zero");
        }
        let mut counts: BTreeMap<AeKey, u128> = BTreeMap::new();
        for key in grid_3x3.iter().flatten() {
            *counts.entry(key.clone()).or_insert(0) += 1;
        }
        if counts.is_empty() {
            return Err("crafting pattern requires at least one grid ingredient");
        }
        let inputs = counts
            .into_iter()
            .map(|(primary, amount)| PatternSlotSpec {
                substitutes: substitutes_map.get(&primary).cloned().unwrap_or_default(),
                remaining_byproduct: byproducts
                    .get(&primary)
                    .map(|(bk, bamt)| (bk.clone(), bamt.saturating_mul(amount))),
                primary,
                amount,
                catalyst: false,
            })
            .collect();

        Ok(Self {
            id,
            recipe_id,
            kind: PatternKind::Crafting {
                grid_3x3,
                allow_substitutes,
                allow_fluid_substitutes,
            },
            inputs,
            outputs: vec![(output, output_count)],
            allow_substitutes,
        })
    }

    pub fn encode_processing(
        id: PatternId,
        recipe_id: Identifier,
        inputs: Vec<PatternSlotSpec>,
        outputs: Vec<(AeKey, u128)>,
    ) -> Result<Self, &'static str> {
        if inputs.is_empty() || outputs.is_empty() {
            return Err("processing pattern requires non-empty inputs and outputs");
        }
        if inputs.iter().any(|s| s.amount == 0) || outputs.iter().any(|(_, a)| *a == 0) {
            return Err("processing pattern quantities must be non-zero");
        }
        let mut merged: Vec<PatternSlotSpec> = Vec::with_capacity(inputs.len());
        for spec in inputs {
            if let Some(existing) = merged.iter_mut().find(|s| {
                s.primary == spec.primary
                    && s.substitutes == spec.substitutes
                    && s.catalyst == spec.catalyst
                    && s.remaining_byproduct == spec.remaining_byproduct
            }) {
                existing.amount = existing.amount.saturating_add(spec.amount);
            } else {
                merged.push(spec);
            }
        }
        if merged.len() > 81 || outputs.len() > 27 {
            return Err("processing pattern exceeds 81 inputs or 27 outputs");
        }
        Ok(Self {
            id,
            recipe_id,
            kind: PatternKind::Processing,
            inputs: merged,
            outputs,
            allow_substitutes: false,
        })
    }

    pub fn encode_smithing(
        id: PatternId,
        recipe_id: Identifier,
        template: AeKey,
        base: AeKey,
        addition: AeKey,
        output: AeKey,
        allow_substitutes: bool,
    ) -> Result<Self, &'static str> {
        let mut counts: BTreeMap<AeKey, u128> = BTreeMap::new();
        for k in [&template, &base, &addition] {
            *counts.entry(k.clone()).or_insert(0) += 1;
        }
        let inputs = counts
            .into_iter()
            .map(|(k, amt)| PatternSlotSpec::exact(k, amt))
            .collect();
        Ok(Self {
            id,
            recipe_id,
            kind: PatternKind::SmithingTable {
                template,
                base,
                addition,
                allow_substitutes,
            },
            inputs,
            outputs: vec![(output, 1)],
            allow_substitutes,
        })
    }

    pub fn encode_stonecutting(
        id: PatternId,
        recipe_id: Identifier,
        input: AeKey,
        output: AeKey,
        output_count: u128,
        allow_substitutes: bool,
    ) -> Result<Self, &'static str> {
        if output_count == 0 {
            return Err("stonecutting output count must be non-zero");
        }
        Ok(Self {
            id,
            recipe_id,
            kind: PatternKind::Stonecutting {
                input: input.clone(),
                allow_substitutes,
            },
            inputs: vec![PatternSlotSpec::exact(input, 1)],
            outputs: vec![(output, output_count)],
            allow_substitutes,
        })
    }

    pub fn primary_output(&self) -> &(AeKey, u128) {
        &self.outputs[0]
    }

    pub const fn is_processing(&self) -> bool {
        matches!(self.kind, PatternKind::Processing)
    }

    /// Translates this encoded pattern into an `mk_acl::automation::PatternBatch` preserving
    /// catalyst non-multiplication flags.
    pub fn to_acl_pattern_batch(&self, batch_id: u64, multiplier: u128) -> PatternBatch {
        let m = multiplier.max(1);
        let inputs = self
            .inputs
            .iter()
            .map(|slot| {
                let qty = if slot.catalyst {
                    slot.amount
                } else {
                    slot.amount.saturating_mul(m)
                };
                PatternInput {
                    key: slot.primary.to_resource_key(),
                    amount: Quantity::new(qty),
                    catalyst: slot.catalyst,
                }
            })
            .collect();

        PatternBatch {
            batch_id,
            recipe_id: self.recipe_id.clone(),
            inputs,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EncodingMode {
    #[default]
    Crafting,
    Processing,
    Smithing,
    Stonecutting,
}

/// Terminal state for encoding & clearing AE2 blank patterns.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PatternEncodingTerminalState {
    pub blank_patterns: u32,
    pub encoded_slot: Option<EncodedPattern>,
    pub mode: EncodingMode,
    pub allow_substitutes: bool,
    pub allow_fluid_substitutes: bool,
}

impl PatternEncodingTerminalState {
    pub fn try_encode(&mut self, pattern: EncodedPattern) -> Result<(), &'static str> {
        if pattern.inputs.is_empty() || pattern.outputs.is_empty() {
            return Err("invalid empty pattern");
        }
        if self.encoded_slot.is_some() {
            return Err("encoded pattern slot already occupied");
        }
        if self.blank_patterns == 0 {
            return Err("no blank patterns available");
        }
        self.blank_patterns -= 1;
        self.encoded_slot = Some(pattern);
        Ok(())
    }

    pub fn reencode(&mut self, pattern: EncodedPattern) -> Result<(), &'static str> {
        if pattern.inputs.is_empty() || pattern.outputs.is_empty() {
            return Err("invalid empty pattern");
        }
        if self.encoded_slot.is_none() {
            if self.blank_patterns == 0 {
                return Err("no blank patterns available");
            }
            self.blank_patterns -= 1;
        }
        self.encoded_slot = Some(pattern);
        Ok(())
    }

    pub fn take_encoded(&mut self) -> Option<EncodedPattern> {
        self.encoded_slot.take()
    }

    pub fn clear_encoded(&mut self) -> bool {
        if self.encoded_slot.take().is_some() {
            self.blank_patterns = self.blank_patterns.saturating_add(1);
            true
        } else {
            false
        }
    }
}

/// Single Pattern Provider panel displayed inside the Pattern Access Terminal.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PatternProviderGroup {
    pub provider_node: GridNodeId,
    pub group_name: String,
    pub visible: bool,
    pub slots: Vec<Option<EncodedPattern>>,
}

/// Searchable remote view over all Pattern Providers on the network.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PatternAccessTerminalState {
    pub groups: Vec<PatternProviderGroup>,
}

fn resource_label(rk: &super::acl::resource::ResourceKey) -> String {
    match rk {
        super::acl::resource::ResourceKey::Item(id)
        | super::acl::resource::ResourceKey::Fluid(id)
        | super::acl::resource::ResourceKey::Gas(id) => id.as_str().to_ascii_lowercase(),
        other => format!("{other:?}").to_ascii_lowercase(),
    }
}

impl PatternAccessTerminalState {
    pub fn search(&self, query: &str) -> Vec<(GridNodeId, usize, &EncodedPattern)> {
        let q = query.trim().to_ascii_lowercase();
        let mut out = Vec::new();
        for group in &self.groups {
            if !group.visible {
                continue;
            }
            for (slot_idx, slot) in group.slots.iter().enumerate() {
                let Some(pat) = slot else {
                    continue;
                };
                if q.is_empty()
                    || group.group_name.to_ascii_lowercase().contains(&q)
                    || pat.recipe_id.as_str().to_ascii_lowercase().contains(&q)
                    || pat
                        .outputs
                        .iter()
                        .any(|(k, _)| resource_label(&k.resource).contains(&q))
                    || pat
                        .inputs
                        .iter()
                        .any(|inp| resource_label(&inp.primary.resource).contains(&q))
                {
                    out.push((group.provider_node, slot_idx, pat));
                }
            }
        }
        out
    }
}
