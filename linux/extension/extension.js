// What Wayland does not let Meow do by itself: know the windows, bring one forward, and have a shortcut.
// It only answers to the program that has the name io.github.kushagr1501.Meow on the session bus.
import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import Meta from 'gi://Meta';
import Shell from 'gi://Shell';
import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';

const MEOW = 'io.github.kushagr1501.Meow';
const PATH = '/io/github/kushagr1501/Meow';
const FACE = `<node><interface name="${MEOW}.Desktop">
  <method name="Windows"><arg type="s" direction="out"/></method>
  <method name="Activate"><arg type="u" direction="in"/></method>
  <method name="Shortcut"><arg type="as" direction="in"/><arg type="i" direction="out"/></method>
  <method name="WatchEscape"><arg type="b" direction="in"/></method>
  <method name="HideBar"><arg type="b" direction="in"/></method>
  <signal name="Pressed"/>
  <signal name="Released"/>
  <signal name="Escape"/>
</interface></node>`;
const MODIFIERS = Clutter.ModifierType.MOD1_MASK | Clutter.ModifierType.CONTROL_MASK | Clutter.ModifierType.SHIFT_MASK | Clutter.ModifierType.SUPER_MASK;

export default class Meow extends Extension {
    enable() {
        this._grabs = {};
        this._timer = 0;
        this._owner = null;
        this._watch = Gio.bus_watch_name(Gio.BusType.SESSION, MEOW, Gio.BusNameWatcherFlags.NONE,
            (_c, _n, owner) => { this._owner = owner; }, () => this._alone());
        this._accelerator = global.display.connect('accelerator-activated', (_d, action) => this._struck(action));
        this._object = Gio.DBusExportedObject.wrapJSObject(FACE, this);
        this._object.export(Gio.DBus.session, PATH);
    }

    disable() {
        this._alone();
        Gio.bus_unwatch_name(this._watch);
        global.display.disconnect(this._accelerator);
        this._object.unexport();
        this._object = null;
    }

    /// Meow is gone, or was never there: its keys go back to everyone.
    _alone() {
        this._owner = null;
        this._drop('shortcut');
        this._drop('escape');
        this._stopWaiting();
        this._bar(true);
    }

    /// Other programs get no answer.
    _mine(call, f) {
        if (!this._owner || call.get_sender() !== this._owner) {
            call.return_dbus_error('org.freedesktop.DBus.Error.AccessDenied', 'This is for Meow only.');
            return;
        }
        try {
            call.return_value(f());
        } catch (e) {
            call.return_dbus_error('org.freedesktop.DBus.Error.Failed', `${e}`);
        }
    }

    _tell(signal) {
        if (this._owner)
            Gio.DBus.session.emit_signal(this._owner, PATH, `${MEOW}.Desktop`, signal, null);
    }

    WindowsAsync(_args, call) {
        this._mine(call, () => new GLib.Variant('(s)', [JSON.stringify(this._windows())]));
    }

    _windows() {
        const all = global.get_window_actors().map(a => a.meta_window).filter(w => w && !w.is_override_redirect());
        const focus = global.display.focus_window;
        const kinds = [Meta.WindowType.NORMAL, Meta.WindowType.DIALOG, Meta.WindowType.MODAL_DIALOG, Meta.WindowType.UTILITY];
        const box = r => [r.x, r.y, r.width, r.height];
        const main = global.display.get_primary_monitor();
        const monitors = [...Array(global.display.get_n_monitors()).keys()].sort((a, b) => (b === main) - (a === main));
        return {
            size: [global.screen_width, global.screen_height],
            monitors: monitors.map(i => box(global.display.get_monitor_geometry(i))),
            // The same without the desktop's own bars.
            areas: monitors.map(i => box(global.workspace_manager.get_active_workspace().get_work_area_for_monitor(i))),
            pointer: global.get_pointer().slice(0, 2),
            // While the bar has the keyboard, the window that had it before still counts as the one in front.
            front: (this._isBar(focus) ? this._last() : focus)?.get_stable_sequence() ?? 0,
            bar: this._isBar(focus),
            // The one on top first.
            windows: all.filter(w => kinds.includes(w.get_window_type())).reverse().map(w => ({
                id: w.get_stable_sequence(), pid: w.get_pid(), title: w.get_title() ?? '',
                app: w.get_wm_class() ?? w.get_gtk_application_id() ?? '',
                x11: w.get_client_type() === Meta.WindowClientType.X11,
                scale: w.get_monitor() < 0 ? 1 : global.display.get_monitor_scale(w.get_monitor()),
                frame: box(w.get_frame_rect()), buffer: box(w.get_buffer_rect()),
                hidden: w.minimized || !w.showing_on_its_workspace(),
                owner: w.get_transient_for()?.get_stable_sequence() ?? 0,
            })),
        };
    }

    /// The window that was used last.
    _last() {
        return global.display.get_tab_list(Meta.TabList.NORMAL_ALL, global.workspace_manager.get_active_workspace())[0];
    }

    _isBar(w) {
        return w?.get_wm_class() === 'Meow' && w.get_client_type() === Meta.WindowClientType.X11;
    }

    /// Brings a window forward. 0 is Meow's own bar.
    ActivateAsync([id], call) {
        this._mine(call, () => {
            const w = global.get_window_actors().map(a => a.meta_window).find(m => m && (id ? m.get_stable_sequence() === id : this._isBar(m) && !m.is_override_redirect()));
            if (!w)
                throw new Error('that window is gone');
            if (Main.overview.visible)
                Main.overview.hide();
            Main.activateWindow(w);
            return null;
        });
    }

    /// Takes the first of these that nobody else has, and says which. -1 if there is none.
    ShortcutAsync([ways], call) {
        this._mine(call, () => {
            this._drop('shortcut');
            return new GLib.Variant('(i)', [ways.findIndex(w => this._grab('shortcut', w))]);
        });
    }

    /// While Meow works, Esc comes here. A key that is grabbed does not reach the window, so it is only then.
    WatchEscapeAsync([on], call) {
        this._mine(call, () => {
            this._drop('escape');
            if (on)
                this._grab('escape', 'Escape');
            return null;
        });
    }

    /// Leaves Meow's own bar out of a picture of the screen.
    HideBarAsync([away], call) {
        if (!this._owner || call.get_sender() !== this._owner) {
            this._mine(call, () => null);
            return;
        }
        this._bar(!away);
        // The answer waits until the screen was painted without it.
        let timer = 0;
        const done = () => {
            global.stage.disconnect(painted);
            GLib.source_remove(timer);
            call.return_value(null);
        };
        const painted = global.stage.connect('after-paint', done);
        timer = GLib.timeout_add(GLib.PRIORITY_DEFAULT, 100, () => {
            done();
            return GLib.SOURCE_REMOVE;
        });
        global.stage.queue_redraw();
    }

    _bar(shows) {
        for (const a of global.get_window_actors()) {
            if (this._isBar(a.meta_window))
                a.opacity = shows ? 255 : 0;
        }
    }

    _grab(what, keys) {
        const action = global.display.grab_accelerator(keys, Meta.KeyBindingFlags.IGNORE_AUTOREPEAT);
        if (action === Meta.KeyBindingAction.NONE)
            return false;
        Main.wm.allowKeybinding(Meta.external_binding_name_for_action(action), Shell.ActionMode.NORMAL | Shell.ActionMode.OVERVIEW);
        this._grabs[what] = action;
        return true;
    }

    _drop(what) {
        if (this._grabs[what] !== undefined) {
            global.display.ungrab_accelerator(this._grabs[what]);
            delete this._grabs[what];
        }
    }

    _struck(action) {
        if (action === this._grabs.escape)
            this._tell('Escape');
        if (action !== this._grabs.shortcut)
            return;
        this._tell('Pressed');
        // There is no word when it is let go, but the keys held with it can be looked at.
        this._stopWaiting();
        this._timer = GLib.timeout_add(GLib.PRIORITY_DEFAULT, 20, () => {
            if (global.get_pointer()[2] & MODIFIERS)
                return GLib.SOURCE_CONTINUE;
            this._timer = 0;
            this._tell('Released');
            return GLib.SOURCE_REMOVE;
        });
    }

    _stopWaiting() {
        if (this._timer)
            GLib.source_remove(this._timer);
        this._timer = 0;
    }
}
