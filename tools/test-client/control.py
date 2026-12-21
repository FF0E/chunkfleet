# Test client: Minescript starts this script when the client joins a server (autorun). It runs each call that
# tc.sh writes to the pipe, a Minescript function or a helper below, and writes the result as one JSON line.
import json, os, subprocess, minescript as m
# Minescript does not pass the game's environment to scripts, so run.sh writes this client's pipe folder and screen here.
CFG = json.load(open(os.path.join(os.path.dirname(os.path.abspath(__file__)), 'control.json')))
D = CFG['dir']

def click_slot(slot, button=0):
    """Clicks a slot in the open menu: button 0 is a left click, 1 a right click."""
    J, f, c = m.java_class, m.java_access_field, m.java_call_method
    mc_c, menu_c, player_c = J('net.minecraft.client.Minecraft'), J('net.minecraft.world.inventory.AbstractContainerMenu'), J('net.minecraft.world.entity.player.Player')
    input_c, mode_c = J('net.minecraft.world.inventory.ContainerInput'), J('net.minecraft.client.multiplayer.MultiPlayerGameMode')
    mc = c(0, m.java_member(mc_c, 'getInstance'))   # handle 0 is null, the target for static members
    player = f(mc, m.java_member(mc_c, 'player'))
    menu_id = f(f(player, m.java_member(player_c, 'containerMenu')), m.java_member(menu_c, 'containerId'))
    c(f(mc, m.java_member(mc_c, 'gameMode')), m.java_member(mode_c, 'handleContainerInput'), menu_id,
      m.java_int(slot), m.java_int(button), f(0, m.java_member(input_c, 'PICKUP')), player)
    return True

def screen(path):
    """Saves the whole virtual screen, hotbar and menus included (Minescript's screenshot has the world only)."""
    subprocess.run(['import', '-display', CFG['display'], '-window', 'root', path], check=True)
    return path

HELPERS = {'click_slot': click_slot, 'screen': screen}
def encode(x): return getattr(x, '__dict__', str(x))
while True:
    with open(D + '/in') as pipe:            # waits until tc.sh writes a call
        for line in pipe:
            if not line.strip(): continue
            call = json.loads(line)
            try:
                fn = HELPERS.get(call['fn']) or getattr(m, call['fn'])
                out = {'fn': call['fn'], 'ok': True, 'result': fn(*call.get('args', []), **call.get('kwargs', {}))}
            except Exception as e:
                out = {'fn': call['fn'], 'ok': False, 'error': repr(e)}
            with open(D + '/out', 'a') as o: o.write(json.dumps(out, default=encode) + '\n')
