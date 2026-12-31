#!/usr/bin/env python3
"""Render exact Ratatui cell JSON to PNG+HTML. Requires Pillow; no app code changes.
Run: cargo run -p typing-ui --example visual_frames -- /tmp/typing-visual-qa/cells
Then: python3 tests/scripts/render_visuals.py --input /tmp/typing-visual-qa/cells
"""
import argparse, collections, html, json, pathlib, re
from PIL import Image, ImageDraw, ImageFont
ANSI = {'Black': '#000000', 'Red': '#cd0000', 'Green': '#00cd00', 'Yellow': '#cdcd00', 'Blue': '#0000ee', 'Magenta': '#cd00cd', 'Cyan': '#00cdcd', 'Gray': '#e5e5e5', 'DarkGray': '#7f7f7f', 'LightRed': '#ff0000', 'LightGreen': '#00ff00', 'LightYellow': '#ffff00', 'LightBlue': '#5c5cff', 'LightMagenta': '#ff00ff', 'LightCyan': '#00ffff', 'White': '#ffffff'}

def color(raw, default):
    if raw == 'Reset':
        return default
    if raw in ANSI:
        return ANSI[raw]
    rgb = re.fullmatch('Rgb\\((\\d+), (\\d+), (\\d+)\\)', raw)
    if rgb:
        return '#%02x%02x%02x' % tuple(map(int, rgb.groups()))
    indexed = re.fullmatch('Indexed\\((\\d+)\\)', raw)
    if indexed:
        n = int(indexed.group(1))
        if n < 16:
            return list(ANSI.values())[n]
        if n >= 232:
            return '#%02x%02x%02x' % ((8 + (n - 232) * 10,) * 3)
        n -= 16
        a = (n // 36, n // 6 % 6, n % 6)
        ramp = [0, 95, 135, 175, 215, 255]
        return '#%02x%02x%02x' % tuple((ramp[x] for x in a))
    raise ValueError(raw)

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('--input', required=True)
    ap.add_argument('--output')
    ap.add_argument('--font')
    ap.add_argument('--check', action='store_true')
    a = ap.parse_args()
    inp = pathlib.Path(a.input)
    out = pathlib.Path(a.output or inp.parent / 'screenshots')
    out.mkdir(parents=True, exist_ok=True)
    candidates = [a.font, '/System/Library/Fonts/Menlo.ttc', '/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf']
    font_path = next((p for p in candidates if p and pathlib.Path(p).exists()), None)
    if not font_path:
        raise SystemExit('Pass --font with a monospace TrueType font')
    font = ImageFont.truetype(font_path, 16)
    bold = ImageFont.truetype(font_path, 16, index=1) if 'Menlo' in font_path else font
    cw, ch = (10, 20)
    entries = []
    audit = []
    violations = []
    for path in sorted(inp.glob('*.json')):
        doc = json.loads(path.read_text())
        w, h = (doc['width'], doc['height'])
        regions = {}
        for line in doc['layout'].splitlines():
            match = re.match('([^:]+): x=(\\d+) y=(\\d+) w=(\\d+) h=(\\d+)', line)
            if match:
                regions[match[1]] = tuple(map(int, match.groups()[1:]))

        def problem(message):
            violations.append({'name': path.stem, 'error': message})
        shell = regions.get('app-shell')
        if shell:
            x, y, rw, rh = shell
            if abs(2 * x + rw - w) > 1 or abs(2 * y + rh - h) > 1:
                problem('app shell is not centered within one cell')
        viewport = regions.get('typing-viewport')
        keyboard = regions.get('keyboard')
        if viewport:
            x, y, rw, rh = viewport
            if rh > 5:
                problem('typing viewport exceeds bounded five lines')
            cursor = doc['cursor']
            if cursor.get('visible') and (not (x <= cursor['x'] < x + rw and y <= cursor['y'] < y + rh)):
                problem('visible cursor lies outside typing viewport')
            if keyboard and keyboard[1] < y + rh:
                problem('keyboard overlaps typing viewport')
            if keyboard and w >= 80 and (h >= 24):
                space = regions.get('key-4-space') or regions.get('keyboard-row-4')
                if not space:
                    problem('compact/full keyboard has no spacebar row')
                elif keyboard and (space[1] < keyboard[1] or space[1] + space[3] > keyboard[1] + keyboard[3] - 1):
                    problem('spacebar row is clipped below keyboard')
        if doc['screen'] == 'Lessons':
            plain = ''.join((c['s'] for c in doc['cells']))
            if not re.search('(?:Lesson|Урок)\\s*1\\b', plain):
                problem('selected lesson identity is missing')
        if doc['screen'] == 'Results' and h <= 8:
            plain = ''.join((c['s'] for c in doc['cells']))
            if 'WPM' not in plain or '%' not in plain:
                problem('tiny result headline speed/accuracy is missing')
        actions = regions.get('result-actions')
        details = regions.get('result-details-scroll')
        if actions and details and (actions[1] - (details[1] + details[3]) not in (0, 1, 2)):
            problem('result actions are detached from result details')
        im = Image.new('RGB', (w * cw, h * ch))
        draw = ImageDraw.Draw(im)
        spans = []
        counts = collections.Counter()
        resets = []
        for y in range(h):
            row = []
            for x in range(w):
                c = doc['cells'][y * w + x]
                fg = color(c['fg'], '#dddddd')
                bg = color(c['bg'], '#000000')
                mods = c['m']
                counts[c['bg']] += 1
                if c['bg'] == 'Reset':
                    resets.append([x, y])
                if 'REVERSED' in mods:
                    fg, bg = (bg, fg)
                if 'DIM' in mods:
                    fg = '#%02x%02x%02x' % tuple((int(fg[i:i + 2], 16) // 2 for i in (1, 3, 5)))
                draw.rectangle((x * cw, y * ch, (x + 1) * cw - 1, (y + 1) * ch - 1), fill=bg)
                if c['s'].strip():
                    draw.text((x * cw, y * ch - 1), c['s'], font=bold if 'BOLD' in mods and (not any((9472 <= ord(t) <= 9599 for t in c['s']))) else font, fill=fg)
                if 'UNDERLINED' in mods:
                    draw.line((x * cw, (y + 1) * ch - 3, (x + 1) * cw - 1, (y + 1) * ch - 3), fill=fg)
                if 'CROSSED_OUT' in mods:
                    draw.line((x * cw, y * ch + ch // 2, (x + 1) * cw - 1, y * ch + ch // 2), fill=fg)
                deco = 'underline' if 'UNDERLINED' in mods else 'none'
                row.append(f"""<span style="color:{fg};background:{bg};font-weight:{('bold' if 'BOLD' in mods else 'normal')};text-decoration:{deco}">{html.escape(c['s'] or ' ')}</span>""")
            spans.append(''.join(row))
        cursor = doc['cursor']
        if cursor.get('visible'):
            cx, cy = (cursor['x'], cursor['y'])
            draw.rectangle((cx * cw, cy * ch, cx * cw + 1, (cy + 1) * ch - 1), fill=color(doc['cells'][cy * w + cx]['fg'], '#dddddd'))
        stem = path.stem
        im.save(out / (stem + '.png'))
        cursor = doc['cursor']
        label = f"{doc['screen']} · {doc['language']} · {doc['variant']} · {w}×{h}"
        markup = '<html><meta charset="utf-8"><title>' + html.escape(label) + '</title><body style="background:#252525;color:white"><h2>' + html.escape(label) + '</h2><pre style="font:16px/20px Menlo,monospace;letter-spacing:0;margin:0;width:max-content">' + '\n'.join(spans) + '</pre><p>Actual Ratatui cells; terminal default resolves to black. Reported cursor ' + str(cursor) + '</p><pre>' + html.escape(doc['layout']) + '</pre></body></html>'
        (out / (stem + '.html')).write_text(markup)
        if resets:
            problem('unset background cells: ' + str(len(resets)))
        audit.append({'name': stem, 'cells': w * h, 'background_counts': dict(counts), 'reset_background_cells': len(resets), 'reset_examples': resets[:10], 'cursor': cursor, 'layout': doc['layout']})
        entries.append(f'<a href="{stem}.html"><img loading="lazy" src="{stem}.png" style="max-width:650px"><p>{html.escape(label)}</p></a>')
    (out / 'audit.json').write_text(json.dumps(audit, indent=2))
    (out / 'index.html').write_text('<html><meta charset="utf-8"><title>Typing visual QA</title><body style="background:#252525;color:white;font-family:system-ui"><h1>Actual styled Ratatui buffers</h1>' + ''.join(entries) + '</body></html>')
    if a.check and len(entries) != 400:
        violations.append({'name': 'matrix', 'error': f'expected400frames, found{len(entries)}'})
    (out / 'violations.json').write_text(json.dumps(violations, indent=2))
    failures = [r for r in audit if r['reset_background_cells']]
    print(f'Rendered {len(entries)} PNG+HTML screens to {out}; explicit background missing in {len(failures)} frames')
    if failures:
        print('First missing-background frame:', failures[0]['name'], failures[0]['reset_examples'])
    print(f'Geometry/style violations: {len(violations)}')
    if violations:
        print(json.dumps(violations[:10], indent=2))
    if a.check and violations:
        raise SystemExit(1)
if __name__ == '__main__':
    main()
