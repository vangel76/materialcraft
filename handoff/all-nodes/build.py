"""Build "Ivory Marble Atelier": a bright ornamental marble tile material that uses every atomic node,
plus a gallery with every material-canvas library node, in one graph, through the app's control channel."""
import collections, json, os, pathlib, sys, time
import ctl

ROOT = ctl.ROOT
OUT = pathlib.Path('/home/vangel/Projects/Linux-FIXING/materialcraft-tests/Ivory-Marble-Atelier.mcraft')
ENTRIES = [x for x in json.load(open(ROOT / 'library-tree.json'))['entries']]
BY_GRAPH = {x['graph']: x['id'] for x in ENTRIES if x['type'] == 'instance'}
OUTS = {x['graph']: [o.strip() for o in x['description'].split('Outputs:')[-1].strip(' .').split(',')]
        for x in ENTRIES if x['type'] == 'instance'}
SWITCH, ADD, SUBTRACT, MULTIPLY = 7, 1, 2, 3
problems = []
INPUTS = json.load(open(ROOT / 'instance-inputs.json'))
ONLY = [c for c in os.environ.get('ONLY_CATS', '').split(';') if c]


def t(tag, v):
    return {'t': tag, 'v': v}


def gray(v):
    return [v, v, v, 1]


def hexc(h, a=1.0):
    h = h.lstrip('#')
    return [int(h[i:i + 2], 16) / 255 for i in (0, 2, 4)] + [a]


def quad(id, pattern, children, size=(1, 1), variation=0.1):
    return {'id': id, 'kind': 'paramset', 'children': children, 'parameters': {
        'patterntype': t('int', pattern), 'patternsize': t('float2', list(size)),
        'patternsuppl': t('float', variation), 'blendingmode': t('int', 2)}, 'position': [(id - 1) * 250.0, 0.0]}


TILES = {'root': 1, 'nodes': [quad(1, 0, [2] * 4), quad(2, 0, [3] * 4), quad(3, 9, [None] * 4, (0.94, 0.94), 0.04)]}
RAMP = {'nodes': [
    {'id': 1, 'op': 'get_float2', 'value': t('text', '$pos'), 'pos': [0, 0]},
    {'id': 2, 'op': 'swizzle1', 'inputs': [1], 'value': t('int', 1), 'pos': [190, 0]},
    {'id': 3, 'op': 'const_float1', 'value': t('float', 0.35), 'pos': [190, 180]},
    {'id': 4, 'op': 'mul', 'inputs': [2, 3], 'pos': [390, 60]},
], 'output': 4}
CONST = {'nodes': [{'id': 1, 'op': 'const_float1', 'value': t('float', 0.4), 'pos': [0, 0]}], 'output': 1}
IVORY = [[0.0, '#cdbfa6'], [0.35, '#e6dcc8'], [0.7, '#f4eee2'], [1.0, '#fffcf5']]
VEINS = [[0.0, '#fffaf0'], [0.6, '#efe3c9'], [1.0, '#b99a5b']]


class B:
    def __init__(self, c):
        self.c, self.ids, self.links, self.first_out = c, {}, [], {}

    def cmd(self, cid, **p):
        try:
            return self.c.cmd(cid, **p)
        except Exception as e:
            problems.append(str(e)[:400])
            print('!!', str(e)[:300], flush=True)

    def node(self, key, label, d, x, y, **params):
        r = self.cmd('graph.node.add', **{'def': d, 'at': [x, y], 'params': params, 'label': label})
        if r:
            self.ids[key] = r.get('id', r.get('node'))

    def lib(self, key, label, graph, x, y, **params):
        r = self.cmd('library.add', entry=BY_GRAPH[graph], at=[x, y])
        if not r:
            return
        self.ids[key] = r['result']['id']
        self.first_out[key] = OUTS[graph][0]
        for p, v in params.items():
            self.cmd('graph.node.param', id=self.ids[key], param=p, value=v)

    def wire(self, a, b, port='input', out='output'):
        if a in self.ids and b in self.ids:
            if out == 'output' and a in self.first_out:
                out = self.first_out[a]
            self.cmd('graph.connect', **{'from': self.ids[a], 'fromPort': out, 'to': self.ids[b], 'toPort': port})
            self.links.append((a, b))

    def un(self, key, label, d, x, y, src, port='input', out='output', **params):
        self.node(key, label, d, x, y, **params)
        self.wire(src, key, port, out)

    def lv(self, key, label, x, y, src, lo=0.0, hi=1.0, olo=0.0, ohi=1.0, mid=0.5, out='output'):
        self.un(key, label, 'levels', x, y, src, out=out, in_low=gray(lo), in_high=gray(hi), out_low=gray(olo),
                out_high=gray(ohi), in_mid=gray(mid))

    def bl(self, key, label, x, y, fg, bg, mode=SWITCH, op=1.0, mask=None, fgo='output', bgo='output'):
        self.node(key, label, 'blend', x, y, mode=mode, opacity=op, alpha=False)
        self.wire(bg, key, 'background', bgo)
        self.wire(fg, key, 'foreground', fgo)
        if mask:
            self.wire(mask, key, 'mask')

    def out(self, key, label, y, src, usage, x=5200):
        self.un(key, label, 'output', x, y, src, identifier=key, usage=usage)


def core(b):
    X = lambda i: i * 300.0
    # Sources
    b.node('tiles', 'Marble tile layout', 'fx_map', X(0), 0, color_mode=False)
    b.cmd('graph.pattern.set', id=b.ids['tiles'], pattern=TILES)
    b.lib('mosaic', None, 'tile_generator', X(0), 260, x_amount=32, y_amount=32)
    b.lib('star', None, 'star', X(0), 520)
    b.lib('clouds', None, 'clouds_2', X(0), 780)
    b.lib('perlin', None, 'perlin_noise', X(0), 1040)
    b.lib('crystal', None, 'crystal_1', X(0), 1300)
    b.lib('fractal', None, 'fractal_sum_base', X(0), 1560)
    b.lib('leaks', None, 'grunge_leaks', X(0), 1820)
    b.lib('dirt', None, 'dirt_3', X(0), 2080)
    b.lib('scratches', None, 'grunge_scratches_fine', X(0), 2340)
    b.lib('moisture', None, 'moisture_noise_1', X(0), 2600)
    b.lib('spots', None, 'grunge_spots_dirty', X(0), 2860)
    b.lib('gradient', None, 'gradient_linear_1', X(0), 3120)
    b.node('ramp', 'Grime collects low | Pixel Processor', 'pixel_processor', X(0), 3380, color_mode=False, function=t('function', RAMP))
    b.node('inscription', 'Carved inscription', 'text', X(0), 3640, color_mode=False, text='ATELIER', fontsize=0.12,
           position=[0.5, 0.5])
    b.node('tint_in', 'Tint input', 'input_color', X(0), 3900, identifier='tint', usage=9)
    b.node('mask_in', 'Extra grime mask input', 'input_grayscale', X(0), 4160, identifier='grime_mask', usage=9)
    b.node('value_in', 'Grime value input', 'input_value', X(0), 4420, identifier='grime_amount', usage=9)
    b.node('ivory_flat', 'Ivory base', 'uniform', X(0), 4680, color=hexc('#f6f0e4'))
    b.node('gold', 'Gold inlay color', 'uniform', X(0), 4940, color=hexc('#d9b45a'))
    b.node('grime_col', 'Dust color', 'uniform', X(0), 5200, color=hexc('#9c8f7c'))
    # Ornament and relief
    b.un('star_rep', 'Repeat ornament per tile', 'transformation', X(1), 520, 'star', matrix=[8.0, 0.0, 0.0, 8.0])
    b.un('star_soft', 'Soften ornament', 'blur', X(2), 520, 'star_rep', intensity=1.2)
    b.lv('mosaic_lv', 'Mosaic border depth', X(1), 260, 'mosaic', 0.2, 0.8, 0.45, 0.6)
    b.lv('tile_mask', 'Tile mask', X(1), 0, 'tiles', 0.05, 0.25)
    b.node('tile_dist', 'Distance from grout', 'distance', X(2), 0, distance=24.0, combine=False)
    b.wire('tile_mask', 'tile_dist', 'mask')
    b.wire('tiles', 'tile_dist', 'source')
    b.lib('bevel', None, 'bevel', X(3), 0)
    b.wire('tile_dist', 'bevel', 'input')
    b.bl('orn_relief', 'Raise the ornament', X(4), 260, 'star_soft', 'bevel', ADD, 0.22, bgo='height')
    b.bl('mosaic_relief', 'Mosaic borders', X(5), 260, 'mosaic_lv', 'orn_relief', MULTIPLY, 0.35)
    b.un('emboss', 'Emboss the inscription', 'emboss', X(1), 3640, 'inscription', intensity=4.0, light_angle=0.25)
    b.wire('inscription', 'emboss', 'height')
    b.bl('carved', 'Carve the inscription', X(6), 260, 'inscription', 'mosaic_relief', SUBTRACT, 0.12)
    b.un('sharpen', 'Crisp edges', 'sharpen', X(7), 260, 'carved', intensity=0.6)
    # Marble veins
    b.node('veins_warp', 'Warp crystal into veins', 'warp', X(1), 1300, intensity=6.0)
    b.wire('crystal', 'veins_warp')
    b.wire('clouds', 'veins_warp', 'gradient')
    b.un('veins_dw', 'Flow the veins', 'directional_warp', X(2), 1300, 'veins_warp', intensity=4.0, angle=0.12)
    b.wire('perlin', 'veins_dw', 'intensity_input')
    b.un('veins_curve', 'Thin vein profile', 'curve', X(3), 1300, 'veins_dw',
         curve=t('curve', {'points': [{'x': 0.0, 'y': 0.0}, {'x': 0.7, 'y': 0.1}, {'x': 1.0, 'y': 1.0}]}))
    b.lv('veins', 'Vein strength', X(4), 1300, 'veins_curve', 0.55, 1.0)
    b.lv('fract_lv', 'Soft cloudy body', X(1), 1560, 'fractal', 0.1, 0.9, 0.35, 0.75)
    b.bl('marble', 'Veins in marble', X(5), 1300, 'veins', 'fract_lv', ADD, 0.6)
    # Weathering
    b.lib('slope', None, 'slope_blur_grayscale_2', X(1), 1820)
    b.wire('dirt', 'slope', 'Source')
    b.wire('leaks', 'slope', 'Effect')
    b.un('scratch_dir', 'Brushed scratches', 'directional_blur', X(1), 2340, 'scratches', intensity=6.0, angle=0.0)
    b.bl('grime_low', 'Grime collects low', X(2), 2080, 'ramp', 'slope', MULTIPLY, 1.0)
    b.bl('grime_spots', 'Dusty spots', X(3), 2080, 'spots', 'grime_low', ADD, 0.3)
    b.bl('grime_user', 'Extra mask', X(4), 2080, 'mask_in', 'grime_spots', ADD, 0.2)
    b.bl('weather', 'Weathering amount', X(5), 2080, 'scratch_dir', 'grime_user', ADD, 0.35)
    b.lv('weather_mask', 'Weathering mask', X(6), 2080, 'weather', 0.25, 0.8)
    b.un('weather_dot', None, 'dot', X(7), 2080, 'weather_mask')
    # Height and normal
    b.bl('height_w', 'Wear the surface', X(8), 260, 'weather_dot', 'sharpen', SUBTRACT, 0.05)
    b.lv('height', 'Final height', X(9), 260, 'height_w', 0.0, 1.0, 0.1, 0.9)
    b.out('o_height', 'Height', 0, 'height', 4)
    b.un('normal_macro', 'Tile normal', 'normal', X(10), 260, 'height', intensity=3.0, opengl=True, height_alpha=False)
    b.un('normal_fine', 'Scratch normal', 'normal', X(10), 520, 'scratch_dir', intensity=0.4, opengl=True, height_alpha=False)
    b.lib('nblend', None, 'normal_blend', X(11), 260)
    b.wire('normal_macro', 'nblend', 'NormalBG')
    b.wire('normal_fine', 'nblend', 'NormalFG')
    b.out('o_normal', 'Normal', 300, 'nblend', 1)
    # Base color
    b.un('marble_col', 'Ivory marble palette', 'gradient_map', X(6), 1300, 'marble', gradient=IVORY, interpolation=1)
    b.un('vein_col', 'Golden veins palette', 'gradient_map', X(6), 1560, 'veins', gradient=VEINS, interpolation=1)
    b.bl('marble_veins', 'Veins over marble', X(7), 1300, 'vein_col', 'marble_col', SWITCH, 0.7, mask='veins')
    b.node('gdyn', 'Moisture tint strip', 'gradient_dynamic', X(7), 2600, position=0.5)
    b.wire('moisture', 'gdyn', 'input')
    b.wire('marble_col', 'gdyn', 'gradient')
    b.bl('moist', 'Damp patches', X(8), 1300, 'gdyn', 'marble_veins', MULTIPLY, 0.08)
    b.un('hsl', 'Warm the ivory', 'hsl', X(9), 1300, 'moist', hue=0.5, saturation=0.47, lightness=0.53)
    b.bl('tinted', 'User tint', X(10), 1300, 'tint_in', 'hsl', MULTIPLY, 0.15)
    b.bl('inlay', 'Gold inlay', X(11), 1300, 'gold', 'tinted', SWITCH, 1.0, mask='star_soft')
    b.bl('dusty', 'Dust and grime', X(12), 1300, 'grime_col', 'inlay', SWITCH, 0.55, mask='weather_dot')
    b.bl('carved_col', 'Dark carved letters', X(13), 1300, 'grime_col', 'dusty', MULTIPLY, 0.5, mask='emboss')
    b.out('o_basecolor', 'Base Color', 1300, 'carved_col', 0)
    # Roughness, metallic, AO
    b.un('luma', 'Color brightness', 'grayscale_conversion', X(14), 1600, 'carved_col')
    b.lv('rough_base', 'Polished marble', X(15), 1600, 'luma', 0.0, 1.0, 0.28, 0.14)
    b.bl('rough', 'Grime is matte', X(16), 1600, 'grime_col', 'rough_base', SWITCH, 0.7, mask='weather_dot')
    b.un('rough_g', None, 'grayscale_conversion', X(17), 1600, 'rough')
    b.out('o_roughness', 'Roughness', 1600, 'rough_g', 2)
    b.lv('metal', 'Gold is metal', X(14), 1900, 'star_soft', 0.4, 0.6)
    b.out('o_metallic', 'Metallic', 1900, 'metal', 3)
    b.lib('hbao', None, 'hbao', X(14), 2200)
    b.wire('height', 'hbao', 'input')
    b.out('o_ambientocclusion', 'Ambient Occlusion', 2200, 'hbao', 5)
    b.node('orm', 'Pack AO, roughness, metallic', 'channels_shuffle', X(16), 2500, red=0, green=4, blue=6, alpha=3)
    b.wire('hbao', 'orm', 'input1')
    b.wire('rough', 'orm', 'input2')
    b.out('o_orm', 'Packed ORM', 2500, 'orm', 9)
    # Value nodes
    b.node('vproc', 'Constant grime value | Value Processor', 'value_processor', X(1), 4420, function=t('function', CONST))
    b.wire('weather_mask', 'vproc', 'input0')
    b.cmd('graph.exposed.add', id='weathering', label='Weathering', group='Material controls',
          description='How much dust, grime and scratches cover the marble.', default=0.35, min=0.0, max=1.0,
          editor='slider', bind={'node': b.ids.get('weather'), 'param': 'opacity'})


def gallery(b, top):
    """Every other material-canvas library node, wired from the material's height and base color."""
    used = set()
    for key, nid in b.ids.items():
        used.add(nid)
    core_graphs = {'tile_generator', 'star', 'clouds_2', 'perlin_noise', 'crystal_1', 'fractal_sum_base', 'grunge_leaks',
                   'dirt_3', 'grunge_scratches_fine', 'moisture_noise_1', 'grunge_spots_dirty', 'gradient_linear_1', 'bevel',
                   'slope_blur_grayscale_2', 'normal_blend', 'hbao'}
    b.un('g_gray', 'Gallery gray source', 'dot', -600, top, 'height')
    b.un('g_color', 'Gallery color source', 'dot', -600, top + 200, 'carved_col')
    b.un('g_normal', 'Gallery normal source', 'dot', -600, top + 400, 'nblend')
    cats = collections.OrderedDict()
    seen = set()
    for x in ENTRIES:
        if x['type'] == 'instance' and x['id'] not in seen and x['graph'] not in core_graphs:
            seen.add(x['id'])
            cats.setdefault(x['category'], []).append(x)
    added = []
    y = top
    src = {'g_gray': b.ids['g_gray'], 'g_color': b.ids['g_color'], 'g_normal': b.ids['g_normal']}
    for cat, items in cats.items():
        if ONLY and cat not in ONLY:
            continue
        t0 = time.time()
        cols = 12
        rows = (len(items) + cols - 1) // cols
        b.cmd('graph.frame.add', title=f'Gallery: {cat} ({len(items)})', rect=[-60, y - 80, cols * 300 + 40, rows * 260 + 100])
        mine = []
        for i, x in enumerate(items):
            r = b.cmd('library.add', entry=x['id'], at=[(i % cols) * 300.0, y + (i // cols) * 260.0])
            if r:
                mine.append((r['result']['id'], x))
        t1 = time.time()
        t2 = time.time()
        wired = 0
        for nid, x in mine:
            for name, code in INPUTS.get(x['id'], []):
                source = 'g_normal' if 'normal' in name.lower() else ('g_color' if code == 1 else 'g_gray')
                b.cmd('graph.connect', **{'from': src[source], 'fromPort': 'output', 'to': nid, 'toPort': name})
                wired += 1 
        t3 = time.time()
        b.c.call('ui.inspect', {'query': '\x00', 'limit': 1})
        print(f'{cat}: {len(mine)} added {t1-t0:.1f}s, inspect {t2-t1:.1f}s, {wired} wired {t3-t2:.1f}s, ui {time.time()-t3:.1f}s', flush=True)
        added += mine
        y += rows * 260 + 200
    return added, y


def main():
    c = ctl.Ctl()
    b = B(c)
    if os.environ.get('RESUME'):
        b.cmd('file.open', path=str(OUT))
        c.call('ui.set', {'cookHold': True})
        # core node ids from the saved package, by label/def are not needed: the gallery wires from its own dots
        nodes = c.call('command.run', {'id': 'graph.node.find', 'params': {}}) if False else None
        b.ids.update(json.loads((ROOT / 'core-ids.json').read_text()))
        b.first_out.update(json.loads((ROOT / 'core-outs.json').read_text()))
    else:
        b.cmd('file.new', name='Ivory_Marble_Atelier', template='empty', size=1024, newPackage=True)
        c.call('ui.set', {'cookHold': True})
        b.cmd('graph.format', format='u16')
        core(b)
        print(f'core: {len(b.ids)} nodes, {len(b.links)} links, {len(problems)} problems', flush=True)
        b.node('bitmap', 'Bitmap (needs an image resource)', 'bitmap', -600, -600)
        b.node('svg', 'SVG (needs an SVG resource)', 'svg', -300, -600)
        b.cmd('file.saveAs', path=str(OUT))
        (ROOT / 'core-ids.json').write_text(json.dumps(b.ids))
        (ROOT / 'core-outs.json').write_text(json.dumps(b.first_out))
        print('core saved', flush=True)
    # Tiny graph while wiring: control-channel inspect cooks the whole graph on the UI thread
    added, bottom = gallery(b, 5800)
    b.cmd('file.save')
    (ROOT / 'build-report.json').write_text(json.dumps({'core': b.ids, 'gallery': [[i, x['id']] for i, x in added],
                                                         'problems': problems}, indent=1))
    c.call('ui.set', {'cookHold': False})
    print(f'saved {OUT}; gallery {len(added)}; problems {len(problems)}', flush=True)


if __name__ == '__main__':
    main()
