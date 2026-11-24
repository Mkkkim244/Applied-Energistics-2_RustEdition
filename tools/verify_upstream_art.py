#!/usr/bin/env python3
"""Automated 5-Gate Upstream Art & Content Parity Verifier for Applied Energistics 2 (.hmod).

Checks an assembled `ae2.hmod` against pinned upstream Applied Energistics 2 commit
`e7103ceccb3bcc75e9af6ad66fa83d683f811c4c` (MC 26.3):
  Gate 1: SHA-256 byte-for-byte parity of all 615 PNG textures & 41 `.png.mcmeta` files.
  Gate 2: Complete closure of all 364 `assets/ae2/items/*.json` -> `models/*.json` -> `textures/*.png`.
  Gate 3: Exact SHA-256 parity of all 54 `assets/ae2/screens/**/*.json` + referenced GUI textures.
  Gate 4: Exact SHA-256 parity of all 556 recipes & 101 loot tables (valid JSON, 0 `minecraft:chain`).
  Gate 5: Compiled `assets/ae2/knowledge/guide.json` covers all 125 guidebook `.md` pages and
          every `Multiblock3D` `structure_id` resolves to a valid gzipped NBT structure.
"""

from __future__ import annotations

import argparse
import gzip
import hashlib
import json
import os
import subprocess
import sys
import zipfile
from typing import Any, Dict, Iterable, List, Optional, Set, Tuple

EXPECTED_UPSTREAM_COMMIT = "e7103ceccb3bcc75e9af6ad66fa83d683f811c4c"
AE_COLOR_STEMS = (
    "white",
    "orange",
    "magenta",
    "light_blue",
    "yellow",
    "lime",
    "pink",
    "gray",
    "light_gray",
    "cyan",
    "purple",
    "blue",
    "brown",
    "green",
    "red",
    "black",
    "transparent",
)
AE_CHANNEL_STEMS = (
    "channels_00",
    "channels_01",
    "channels_02",
    "channels_03",
    "channels_04",
    "channels_10",
    "channels_11",
    "channels_12",
    "channels_13",
    "channels_14",
)


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def collect_upstream_files(cache_dir: str, subpath: str) -> Dict[str, bytes]:
    found: Dict[str, bytes] = {}
    for base in ("src/main/resources", "src/generated/resources"):
        root = os.path.join(cache_dir, base)
        target = os.path.join(root, subpath)
        if not os.path.isdir(target):
            continue
        for dp, _, fns in os.walk(target):
            for fn in fns:
                full = os.path.join(dp, fn)
                rel = os.path.relpath(full, root).replace("\\", "/")
                with open(full, "rb") as f:
                    found[rel] = f.read()
    return found


def check_git_commit(cache_dir: str) -> str:
    res = subprocess.run(
        ["git", "-C", cache_dir, "rev-parse", "HEAD"],
        capture_output=True,
        text=True,
        check=True,
    )
    rev = res.stdout.strip()
    if rev != EXPECTED_UPSTREAM_COMMIT:
        raise RuntimeError(
            f"upstream cache HEAD is {rev}, expected pinned {EXPECTED_UPSTREAM_COMMIT}"
        )
    return rev


def extract_model_refs_from_item(node: object, out: Set[str]) -> None:
    if isinstance(node, dict):
        for k in ("model", "base", "fallback", "colored_model", "uncolored_model"):
            v = node.get(k)
            if isinstance(v, str) and ":" in v:
                out.add(v)
        for v in node.values():
            extract_model_refs_from_item(v, out)
    elif isinstance(node, list):
        for item in node:
            extract_model_refs_from_item(item, out)


def extract_texture_refs(val: object, out: Set[str]) -> None:
    if isinstance(val, dict):
        for k, v in val.items():
            if k == "texture" and isinstance(v, str):
                out.add(v)
            else:
                extract_texture_refs(v, out)
    elif isinstance(val, list):
        for item in val:
            extract_texture_refs(item, out)


def contains_legacy_chain(val: object) -> bool:
    if isinstance(val, str):
        return val == "minecraft:chain"
    if isinstance(val, dict):
        return "minecraft:chain" in val or any(contains_legacy_chain(v) for v in val.values())
    if isinstance(val, list):
        return any(contains_legacy_chain(v) for v in val)
    return False


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("hmod", help="Path to built ae2.hmod")
    parser.add_argument(
        "--cache",
        default=".cache/upstream/ae2",
        help="Path to sparse upstream AE2 checkout",
    )
    args = parser.parse_args()

    if not os.path.isfile(args.hmod):
        print(f"ERROR: missing hmod archive: {args.hmod}", file=sys.stderr)
        return 1
    if not os.path.isdir(args.cache):
        print(f"ERROR: missing upstream cache dir: {args.cache}", file=sys.stderr)
        return 1

    rev = check_git_commit(args.cache)
    print(f"[Gate 0] Upstream cache pinned at {rev}")

    with zipfile.ZipFile(args.hmod, "r") as zf:
        hmod_files: Dict[str, bytes] = {
            info.filename: zf.read(info.filename)
            for info in zf.infolist()
            if not info.is_dir()
        }

    errors: List[str] = []

    # Gate 1: 615 PNGs & 41 .png.mcmeta SHA-256 parity
    up_textures = collect_upstream_files(args.cache, "assets/ae2/textures")
    up_pngs = {k: v for k, v in up_textures.items() if k.endswith(".png")}
    up_mcmeta = {k: v for k, v in up_textures.items() if k.endswith(".png.mcmeta")}

    for rel, raw in sorted(up_pngs.items()):
        got = hmod_files.get(rel)
        if got is None:
            errors.append(f"Gate 1: missing PNG `{rel}`")
        elif sha256(got) != sha256(raw):
            errors.append(f"Gate 1: SHA-256 mismatch on PNG `{rel}`")

    for rel, raw in sorted(up_mcmeta.items()):
        got = hmod_files.get(rel)
        if got is None:
            errors.append(f"Gate 1: missing mcmeta `{rel}`")
        elif sha256(got) != sha256(raw):
            errors.append(f"Gate 1: SHA-256 mismatch on mcmeta `{rel}`")

    print(f"[Gate 1] Checked {len(up_pngs)} PNGs and {len(up_mcmeta)} .png.mcmeta files")

    # Gate 2: items/*.json -> models/**/*.json -> textures/**/*.png closure
    up_items = collect_upstream_files(args.cache, "assets/ae2/items")
    up_models = collect_upstream_files(args.cache, "assets/ae2/models")
    checked_models: Set[str] = set()
    broken_model_refs = 0
    broken_tex_refs = 0

    def extract_texture_id(tex_val: object) -> Optional[str]:
        if isinstance(tex_val, str):
            return tex_val
        if isinstance(tex_val, dict) and isinstance(tex_val.get("sprite"), str):
            return tex_val["sprite"]
        return None

    def check_texture_ref(mpath: str, tex_id: str) -> None:
        nonlocal broken_tex_refs
        if not tex_id.startswith("ae2:"):
            return
        if tex_id.endswith("/_color_"):
            prefix = tex_id[4 : -len("/_color_")]
            for stem in AE_COLOR_STEMS:
                tpath = f"assets/ae2/textures/{prefix}/{stem}.png"
                if tpath not in hmod_files:
                    errors.append(
                        f"Gate 2: model `{mpath}` template texture `{tex_id}` missing `{tpath}`"
                    )
                    broken_tex_refs += 1
            return
        if tex_id.endswith("/_channels_"):
            prefix = tex_id[4 : -len("/_channels_")]
            for stem in AE_CHANNEL_STEMS:
                tpath = f"assets/ae2/textures/{prefix}/{stem}.png"
                if tpath not in hmod_files:
                    errors.append(
                        f"Gate 2: model `{mpath}` template texture `{tex_id}` missing `{tpath}`"
                    )
                    broken_tex_refs += 1
            return
        tpath = f"assets/ae2/textures/{tex_id[4:]}.png"
        if tpath not in hmod_files:
            errors.append(
                f"Gate 2: model `{mpath}` references missing texture `{tpath}`"
            )
            broken_tex_refs += 1

    def resolve_alias(merged: Dict[str, str], slot_or_ref: str) -> Optional[str]:
        cur = slot_or_ref
        seen_keys: Set[str] = set()
        while cur.startswith("#"):
            key = cur[1:]
            if key in seen_keys or key not in merged:
                return None
            seen_keys.add(key)
            cur = merged[key]
        return cur

    def resolve_effective_textures(
        model_id: str,
    ) -> Tuple[Dict[str, str], Optional[List[Any]], bool, bool]:
        chain: List[Dict[str, Any]] = []
        seen_models: Set[str] = set()
        cur_id: Optional[str] = model_id
        has_external_parent = False
        has_loader = False
        while isinstance(cur_id, str) and cur_id.startswith("ae2:") and cur_id not in seen_models:
            seen_models.add(cur_id)
            cur_path = f"assets/ae2/models/{cur_id[4:]}.json"
            cur_raw = hmod_files.get(cur_path)
            if cur_raw is None:
                break
            cur_json = json.loads(cur_raw)
            chain.append(cur_json)
            if isinstance(cur_json.get("loader"), str):
                has_loader = True
            parent_id = cur_json.get("parent")
            if isinstance(parent_id, str) and not parent_id.startswith("ae2:"):
                has_external_parent = True
                break
            cur_id = parent_id if isinstance(parent_id, str) else None

        merged: Dict[str, str] = {}
        for node in reversed(chain):
            tex_map = node.get("textures")
            if isinstance(tex_map, dict):
                for k, v in tex_map.items():
                    tid = extract_texture_id(v)
                    if tid is not None:
                        merged[k] = tid

        elements: Optional[List[Any]] = None
        for node in chain:
            elems = node.get("elements")
            if isinstance(elems, list):
                elements = elems
                break

        return merged, elements, has_external_parent, has_loader

    def verify_model_chain(model_id: str) -> None:
        nonlocal broken_model_refs
        if not model_id.startswith("ae2:") or model_id in checked_models:
            return
        checked_models.add(model_id)
        mpath = f"assets/ae2/models/{model_id[4:]}.json"
        raw = hmod_files.get(mpath)
        if raw is None:
            errors.append(f"Gate 2: missing model `{mpath}` referenced by `{model_id}`")
            broken_model_refs += 1
            return
        mjson = json.loads(raw)
        parent = mjson.get("parent")
        if isinstance(parent, str) and parent.startswith("ae2:"):
            verify_model_chain(parent)

        children = mjson.get("children")
        if isinstance(children, dict):
            for child_val in children.values():
                if isinstance(child_val, str) and child_val.startswith("ae2:"):
                    verify_model_chain(child_val)
                elif isinstance(child_val, dict):
                    cparent = child_val.get("parent")
                    if isinstance(cparent, str) and cparent.startswith("ae2:"):
                        verify_model_chain(cparent)

        merged, elements, has_external_parent, has_loader = resolve_effective_textures(model_id)
        if not has_external_parent and elements is not None and not has_loader:
            referenced_tex_ids: Set[str] = set()
            for elem in elements:
                if not isinstance(elem, dict):
                    continue
                faces = elem.get("faces")
                if not isinstance(faces, dict):
                    continue
                for face in faces.values():
                    if not isinstance(face, dict):
                        continue
                    ftex = face.get("texture")
                    if isinstance(ftex, str):
                        resolved = resolve_alias(merged, ftex)
                        if resolved is not None:
                            referenced_tex_ids.add(resolved)
            if "particle" in merged:
                resolved_particle = resolve_alias(merged, "#particle")
                if resolved_particle is not None:
                    referenced_tex_ids.add(resolved_particle)
            for tex_id in sorted(referenced_tex_ids):
                check_texture_ref(mpath, tex_id)
        else:
            textures = mjson.get("textures")
            if isinstance(textures, dict):
                for tex_val in textures.values():
                    tex_id = extract_texture_id(tex_val)
                    if tex_id is None or tex_id.startswith("#"):
                        continue
                    check_texture_ref(mpath, tex_id)

    for item_path in sorted(up_items):
        if item_path not in hmod_files:
            errors.append(f"Gate 2: missing item descriptor `{item_path}`")
            continue
        item_json = json.loads(hmod_files[item_path])
        model_refs: Set[str] = set()
        extract_model_refs_from_item(item_json.get("model"), model_refs)
        for ref in sorted(model_refs):
            verify_model_chain(ref)

    for mpath in sorted(up_models):
        if mpath not in hmod_files:
            errors.append(f"Gate 2: missing upstream model `{mpath}`")
        else:
            stem = mpath[len("assets/ae2/models/") : -len(".json")]
            verify_model_chain(f"ae2:{stem}")

    print(
        f"[Gate 2] Checked {len(up_items)} item descriptors & {len(checked_models)} AE2 models "
        f"(broken_models={broken_model_refs}, broken_textures={broken_tex_refs})"
    )

    # Gate 3: 54 screens/*.json SHA-256 + GUI texture references
    up_screens = collect_upstream_files(args.cache, "assets/ae2/screens")
    screen_tex_refs: Set[str] = set()
    for rel, raw in sorted(up_screens.items()):
        got = hmod_files.get(rel)
        if got is None:
            errors.append(f"Gate 3: missing screen `{rel}`")
            continue
        if sha256(got) != sha256(raw):
            errors.append(f"Gate 3: SHA-256 mismatch on screen `{rel}`")
        extract_texture_refs(json.loads(got), screen_tex_refs)

    for tex in sorted(screen_tex_refs):
        clean = tex[4:] if tex.startswith("ae2:") else tex
        tpath = f"assets/ae2/textures/{clean}"
        if tpath not in hmod_files:
            errors.append(f"Gate 3: screen references missing GUI texture `{tpath}`")

    print(
        f"[Gate 3] Checked {len(up_screens)} screen stylesheets and {len(screen_tex_refs)} GUI textures"
    )

    # Gate 4: 556 recipes & 101 loot tables SHA-256 + 0 minecraft:chain
    up_recipes = collect_upstream_files(args.cache, "data/ae2/recipe")
    up_loot = collect_upstream_files(args.cache, "data/ae2/loot_table")
    for label, group in (("recipe", up_recipes), ("loot_table", up_loot)):
        for rel, raw in sorted(group.items()):
            got = hmod_files.get(rel)
            if got is None:
                errors.append(f"Gate 4: missing {label} `{rel}`")
                continue
            if sha256(got) != sha256(raw):
                errors.append(f"Gate 4: SHA-256 mismatch on {label} `{rel}`")
            parsed = json.loads(got)
            if contains_legacy_chain(parsed):
                errors.append(f"Gate 4: {label} `{rel}` contains legacy `minecraft:chain`")

    print(f"[Gate 4] Checked {len(up_recipes)} recipes and {len(up_loot)} loot tables")

    # Gate 5: GuideME KnowledgeBook & 3D .nbt structures
    guide_root = os.path.join(args.cache, "guidebook")
    up_md_count = sum(
        1 for dp, _, fns in os.walk(guide_root) for fn in fns if fn.endswith(".md")
    )
    up_snbt_count = sum(
        1 for dp, _, fns in os.walk(guide_root) for fn in fns if fn.endswith(".snbt")
    )
    guide_bytes = hmod_files.get("assets/ae2/knowledge/guide.json")
    if guide_bytes is None:
        errors.append("Gate 5: missing `assets/ae2/knowledge/guide.json`")
    else:
        book = json.loads(guide_bytes)
        entries = book.get("entries", {})
        if len(entries) != up_md_count:
            errors.append(
                f"Gate 5: guide.json has {len(entries)} entries, expected {up_md_count}"
            )
        checked_nbt = 0
        for eid, entry in entries.items():
            for page in entry.get("pages", []):
                if page.get("type") == "multiblock3_d":
                    sid = page.get("structure_id", "")
                    if not sid.startswith("ae2:"):
                        errors.append(f"Gate 5: invalid structure_id `{sid}` in `{eid}`")
                        continue
                    nbt_path = f"data/ae2/structure/{sid[4:]}.nbt"
                    nbt_raw = hmod_files.get(nbt_path)
                    if nbt_raw is None:
                        errors.append(f"Gate 5: missing structure NBT `{nbt_path}`")
                        continue
                    raw_nbt = gzip.decompress(nbt_raw)
                    if len(raw_nbt) < 4 or raw_nbt[0] != 10 or raw_nbt[-1] != 0:
                        errors.append(f"Gate 5: invalid NBT root compound in `{nbt_path}`")
                    checked_nbt += 1
        guide_nbts = [
            p for p in hmod_files if p.startswith("data/ae2/structure/guide/") and p.endswith(".nbt")
        ]
        if len(guide_nbts) != up_snbt_count:
            errors.append(
                f"Gate 5: packaged {len(guide_nbts)} guide NBT structures, expected {up_snbt_count}"
            )
        print(
            f"[Gate 5] Checked {len(entries)} guide entries, {len(guide_nbts)} guide NBTs ({checked_nbt} referenced scenes)"
        )

    # Gate 6: Horizon Creative Tab, Display, Classic rv6, GUI Atlas, Baked Parts & CTM Readiness
    def contains_foreign_ae2_feature(node: Any) -> Optional[str]:
        forbidden = {
            "ae2:facade",
            "ae2:color_applicator",
            "ae2:memory_card_identity",
            "ae2:meteorite_compass",
            "ae2:color",
            "ae2:storage_cell_state",
            "ae2:portable_cell_color",
            "ae2:energy_fill_level",
        }
        if isinstance(node, dict):
            for k in ("type", "property"):
                v = node.get(k)
                if isinstance(v, str) and v in forbidden:
                    return v
            for v in node.values():
                hit = contains_foreign_ae2_feature(v)
                if hit is not None:
                    return hit
        elif isinstance(node, list):
            for v in node:
                hit = contains_foreign_ae2_feature(v)
                if hit is not None:
                    return hit
        return None

    tab_main_raw = hmod_files.get("data/ae2/horizon/creative_tab/main.json")
    tab_fac_raw = hmod_files.get("data/ae2/horizon/creative_tab/facades.json")
    checked_tab_items = 0
    if tab_main_raw is None or tab_fac_raw is None:
        errors.append("Gate 6: missing creative_tab main.json or facades.json")
    else:
        tab_main = json.loads(tab_main_raw)
        tab_fac = json.loads(tab_fac_raw)
        main_list = tab_main.get("items", [])
        if len(main_list) < 340:
            errors.append(f"Gate 6: creative_tab/main has {len(main_list)} items, expected >= 340")
        forbidden_tab_stems = {
            "crafting_pattern",
            "processing_pattern",
            "smithing_table_pattern",
            "stonecutting_pattern",
            "wrapped_generic_stack",
            "matrix_frame",
            "facade",
            "missing_content",
            "paint",
        }
        for item_id in main_list:
            stem = item_id[4:] if item_id.startswith("ae2:") else item_id
            if stem.startswith("debug_") or stem in forbidden_tab_stems:
                errors.append(f"Gate 6: creative_tab/main must exclude `{item_id}`")
        for item_id in list(main_list) + list(tab_fac.get("items", [])):
            if not isinstance(item_id, str) or not item_id.startswith("ae2:"):
                continue
            stem = item_id[4:]
            dpath = f"assets/ae2/items/{stem}.json"
            draw = hmod_files.get(dpath)
            if draw is None:
                errors.append(f"Gate 6: missing item descriptor `{dpath}` for creative tab item `{item_id}`")
                continue
            checked_tab_items += 1
            dval = json.loads(draw)
            if isinstance(dval.get("model"), dict) and dval["model"].get("type") == "minecraft:empty":
                errors.append(f"Gate 6: `{dpath}` uses invisible `minecraft:empty`")
            bad = contains_foreign_ae2_feature(dval)
            if bad is not None:
                errors.append(f"Gate 6: `{dpath}` uses unsupported foreign feature `{bad}`")

    for lang_rel in ("assets/ae2/lang/en_us.json", "assets/ae2/lang/zh_cn.json"):
        lraw = hmod_files.get(lang_rel)
        if lraw is None:
            errors.append(f"Gate 6: missing lang file `{lang_rel}`")
            continue
        lmap = json.loads(lraw)
        req_keys = [
            "itemGroup.ae2.main",
            "itemGroup.ae2.facades",
            "entity.ae2.fluix_researcher",
            "entity.ae2.tiny_tnt_primed",
        ]
        for p in hmod_files:
            if p.startswith("data/ae2/horizon/block/") and p.endswith(".json"):
                bdecl = json.loads(hmod_files[p])
                if bdecl.get("item", True) is not False:
                    stem = p[len("data/ae2/horizon/block/") : -len(".json")]
                    req_keys.append(f"block.ae2.{stem}")
            elif p.startswith("data/ae2/horizon/item/") and p.endswith(".json"):
                stem = p[len("data/ae2/horizon/item/") : -len(".json")]
                req_keys.append(f"item.ae2.{stem}")
        missing_lang = [k for k in req_keys if not isinstance(lmap.get(k), str) or not lmap[k].strip()]
        if missing_lang:
            errors.append(
                f"Gate 6: `{lang_rel}` missing {len(missing_lang)} keys (first: `{missing_lang[0]}`)"
            )

    for rv6_tex in (
        "assets/ae2/textures/block/grindstone.png",
        "assets/ae2/textures/block/security_station_top.png",
        "assets/ae2/textures/item/biometric_card.png",
        "assets/ae2/textures/item/certus_crystal_seed.png",
        "assets/ae2/textures/item/pure_certus_quartz_crystal.png",
        "assets/ae2/textures/item/pure_fluix_crystal.png",
        "assets/ae2/textures/item/pure_nether_quartz_crystal.png",
        "assets/ae2/textures/guis/grinder.png",
        "assets/ae2/textures/guis/security_station.png",
    ):
        raw_png = hmod_files.get(rv6_tex)
        if raw_png is None or len(raw_png) <= 120:
            sz = 0 if raw_png is None else len(raw_png)
            errors.append(f"Gate 6: classic rv6 texture `{rv6_tex}` missing or gray placeholder ({sz}B)")

    gui_mirror_count = 0
    for p, raw_bytes in hmod_files.items():
        if p.startswith("assets/ae2/textures/guis/") and p.endswith(".png"):
            rel = p[len("assets/ae2/textures/guis/") :]
            mpath = f"assets/ae2/textures/gui/ae2_screens/{rel}"
            mbytes = hmod_files.get(mpath)
            if mbytes is None or sha256(mbytes) != sha256(raw_bytes):
                errors.append(f"Gate 6: missing or mismatched HudAtlas GUI mirror `{mpath}`")
            else:
                gui_mirror_count += 1

    baked_parts = [
        p for p in hmod_files if p.startswith("assets/ae2/models/part/baked/") and p.endswith(".json")
    ]
    if len(baked_parts) < 176:
        errors.append(f"Gate 6: found {len(baked_parts)} baked part models, expected >= 176")
    for bp in baked_parts:
        btxt = hmod_files[bp].decode("utf-8", errors="replace")
        for ph in ("_color_", "_channels_", "_type_"):
            if ph in btxt:
                errors.append(f"Gate 6: baked part `{bp}` contains unresolved `{ph}`")

    ctm_path = "assets/ae2/optifine/ctm/fluix_block/fluix_block.properties"
    ctm_raw = hmod_files.get(ctm_path)
    if ctm_raw is None:
        errors.append(f"Gate 6: missing OptiFine CTM rule `{ctm_path}`")
    else:
        for line in ctm_raw.decode("utf-8", errors="replace").splitlines():
            if line.startswith("tiles="):
                for tile in line[6:].split():
                    if tile.startswith("ae2:"):
                        tp = f"assets/ae2/textures/{tile[4:]}.png"
                        if tp not in hmod_files:
                            errors.append(f"Gate 6: CTM tile `{tile}` missing `{tp}`")

    for bm in (
        "assets/ae2/models/block/sky_stone_chest.json",
        "assets/ae2/models/block/smooth_sky_stone_chest.json",
        "assets/ae2/models/block/matrix_frame.json",
    ):
        bm_raw = hmod_files.get(bm)
        if bm_raw is None:
            errors.append(f"Gate 6: missing block model `{bm}`")
        else:
            bm_obj = json.loads(bm_raw)
            if not bm_obj.get("elements") and not bm_obj.get("parent"):
                errors.append(f"Gate 6: block model `{bm}` has no `elements` or `parent`")

    topics_raw = hmod_files.get("assets/ae2/knowledge/guide_item_topics.json")
    if topics_raw is None:
        errors.append("Gate 6: missing `assets/ae2/knowledge/guide_item_topics.json`")
    else:
        topics = json.loads(topics_raw)
        if len(topics) < 80:
            errors.append(f"Gate 6: guide_item_topics.json has {len(topics)} entries, expected >= 80")

    print(
        f"[Gate 6] Checked {checked_tab_items} creative items, {gui_mirror_count} HudAtlas GUI mirrors, "
        f"{len(baked_parts)} baked part models, CTM, chest/matrix geometry, and guide topics"
    )

    if errors:
        print(f"\nFAILED with {len(errors)} error(s):", file=sys.stderr)
        for e in errors[:50]:
            print(f"  - {e}", file=sys.stderr)
        return 1

    print("\nALL 6 UPSTREAM PARITY GATES PASSED (0 errors, 100% SHA-256 art + Horizon parity).")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
