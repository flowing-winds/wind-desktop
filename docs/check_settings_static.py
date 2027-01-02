from pathlib import Path
import re


def code_tokens(text):
    pattern = re.compile(
        r'//[^\n]*|/\*|\*/|b?r(?P<hashes>\#*)"|b?"|b?\x27(?:\\.|[^\x27\n\\])\x27|[(){}\[\]]'
    )
    index = 0
    while match := pattern.search(text, index):
        token = match.group()
        index = match.end()
        if token.startswith('//') or token.startswith("'") or token.startswith("b'"):
            continue
        if token == '/*':
            depth = 1
            while depth:
                nested = re.search(r'/\*|\*/', text[index:])
                if not nested:
                    raise ValueError('unclosed block comment')
                depth += 1 if nested.group() == '/*' else -1
                index += nested.end()
            continue
        if token.endswith('"'):
            hashes = match.groupdict().get('hashes')
            if hashes is not None:
                end = text.find('"' + hashes, index)
                if end < 0:
                    raise ValueError('unclosed raw string')
                index = end + 1 + len(hashes)
            else:
                closed = re.search(r'(?<!\\)(?:\\\\)*"', text[index:])
                if not closed:
                    raise ValueError('unclosed string')
                index += closed.end()
            continue
        if token in '(){}[]':
            yield token, match.start()


def validate(path):
    text = path.read_text(encoding='utf-8-sig')
    stack = []
    pairs = {')': '(', '}': '{', ']': '['}
    for token, position in code_tokens(text):
        if token in '({[':
            stack.append((token, position))
        elif not stack or stack.pop()[0] != pairs[token]:
            line = text.count('\n', 0, position) + 1
            raise ValueError(f'{path.name}:{line} has an unmatched {token}')
    if stack:
        token, position = stack[-1]
        line = text.count('\n', 0, position) + 1
        raise ValueError(f'{path.name}:{line} has an unclosed {token}')
    return text


root = Path(__file__).resolve().parents[1]
sources = {path.name: validate(path) for path in (root / 'src' / 'settings').glob('*.rs')}
layout = sources['layout.rs']
actions = sources['actions.rs']
paint = sources['paint.rs']
module = sources['mod.rs']
model = sources['model.rs']

assert len(re.findall(r'(?m)^    PageModel \{', layout)) == 11
assert len(re.findall(r'(?m)^        focus_targets(?:[:,])', layout)) == 11
assert 'page_cache_after_slider' not in actions
assert 'layout::px(' not in actions
assert 'paint_buffer(state, &buffer, caption_only, rect)' not in module
assert 'paint_buffer_region(state, &buffer, caption_only, rect)' in module
assert 'state.page_cache = Some(page);' in paint
assert 'PageDotsPreview' in paint and 'PageDotsPreview' in layout

for field in ['hover_rect', 'pressed', 'pressed_rect', 'keyboard_focus', 'page_cache',
              'wheel_remainder', 'appearance_cache', 'wallpaper_previews',
              'appearance_cache_builds', 'wallpaper_preview_builds']:
    assert re.search(rf'pub {field}:', model)
    assert re.search(rf'(?m)^            {field}:', model)

assert 'if pointer { state.drag = Some' in actions
assert 'if pointer && state.engine_search.trim().is_empty()' in actions
assert 'VK_TAB' in module and '1 | 9 | 13 | 27' in module
assert 'released_target(pressed, hit.map(|(target, _)| target))' in actions
assert 'dirty.extend(update_hover(state, hit));' in actions
assert 'Target::Field(field) => field_control(page, field)' in actions
assert 'SendMessageW(owner as HWND, WM_KEYDOWN, VK_TAB as usize, lparam)' in module
assert 'refresh_slider_widget(page, id, current)' in actions
assert 'state.desktop.theme.page_dot_color' in paint

wheel = actions.split('pub fn on_wheel(', 1)[1].split('pub fn on_key(', 1)[0]
assert 'InvalidateRect(hwnd, &viewport, 0)' in wheel
assert 'invalidate(app)' not in wheel
assert 'if has_fields { sync_edits(app); }' in wheel
assert 'wheel_distance(state, delta, step)' in wheel
assert 'delta / 120' not in wheel
assert 'state.wheel_remainder = (units % 120) as i32' in actions
assert 'if scroll_redraw {' in actions and 'scroll_redraw = true' in actions
assert 'copy_appearance_cache(graphics, state, dirty)' in paint
assert 'prepare_appearance_cache(state, &layout)' in paint
assert 'cache.bitmap.hdc, rect.left, rect.top + state.scroll - cache.scroll_start' in paint
assert 'MAX_APPEARANCE_CACHE_BYTES: usize = 32 * 1024 * 1024' in paint
assert 'MAX_WALLPAPER_PREVIEW_PIXELS: usize = 4 * 1024 * 1024' in paint
assert 'WALLPAPER_TILE_SIZE: i32 = 1024' in paint
assert 'GdipGetVisibleClipBoundsI(graphics, &mut clip)' in paint
assert 'paint_wallpaper_tiles(graphics, state, reference, source, draw)' in paint
assert 'InterpolationModeNearestNeighbor' in paint
assert 'WidgetKind::ThemeCard { selected: true, .. }) { 12 } else { 3 }' in paint
assert 'should_paint_widget(widget, dirty, scale)' in paint
assert 'appearance_scroll_cache_matches_reference_and_keeps_feedback_live' in module
assert 'appearance_cache_rebuilds_for_visual_changes_and_bounds_portrait_memory' in module
assert 'oversized_wallpaper_tiles_keep_sampling_stable' in module
assert 'measure_settings_appearance_scroll' in module
assert 'measure_settings_appearance_scroll' in (root / '.github' / 'workflows' / 'windows-build.yml').read_text(encoding='utf-8')

print(f'UTF-8 and delimiter checks passed for {len(sources)} Rust settings files.')
print('Page model fields, cache paths, keyboard forwarding and release targets passed static checks.')
print('Appearance scroll viewport, bounded native bitmap cache and performance test wiring passed static checks.')
print('Compilation, Windows API binding checks and runtime regressions remain for Windows Actions.')
