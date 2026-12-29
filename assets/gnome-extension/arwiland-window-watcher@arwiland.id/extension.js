import Gio from 'gi://Gio';
import Meta from 'gi://Meta';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';

const DBUS_IFACE = `
<node>
  <interface name="org.arwiland.WindowWatcher">
    <method name="IsMaximized">
      <arg type="b" direction="out" name="maximized"/>
    </method>
  </interface>
</node>`;

function isOnPrimaryMonitor(win) {
    if (typeof win.is_on_primary_monitor === 'function')
        return win.is_on_primary_monitor();
    return win.get_monitor() === global.display.get_primary_monitor();
}

function isNormalPrimaryWindow(win) {
    if (!win || win.minimized || win.is_override_redirect())
        return false;
    const wt = win.get_window_type();
    if (
        wt === Meta.WindowType.DESKTOP ||
        wt === Meta.WindowType.DOCK ||
        wt === Meta.WindowType.SPLASHSCREEN ||
        wt === Meta.WindowType.NOTIFICATION ||
        wt === Meta.WindowType.DROPDOWN_MENU ||
        wt === Meta.WindowType.POPUP_MENU ||
        wt === Meta.WindowType.TOOLTIP
    )
        return false;
    return isOnPrimaryMonitor(win);
}

function isWindowMaximized(win) {
    if (!isNormalPrimaryWindow(win))
        return false;
    if (typeof win.is_fullscreen === 'function' && win.is_fullscreen())
        return true;
    if (win.fullscreen === true)
        return true;
    if (typeof win.is_maximized === 'function' && win.is_maximized())
        return true;
    if (win.maximized_horizontally === true && win.maximized_vertically === true)
        return true;
    if (Meta.MaximizeFlags) {
        if (typeof win.get_maximize_flags === 'function' &&
            win.get_maximize_flags() === Meta.MaximizeFlags.BOTH)
            return true;
        if (typeof win.get_maximized === 'function' &&
            win.get_maximized() === Meta.MaximizeFlags.BOTH)
            return true;
    }
    if (typeof win.is_monitor_sized === 'function' && win.is_monitor_sized())
        return true;

    // Fallback for frameless/borderless windows filling the primary work area
    if (typeof win.get_frame_rect === 'function' &&
        typeof win.get_work_area_current_monitor === 'function') {
        const frame = win.get_frame_rect();
        const work = win.get_work_area_current_monitor();
        if (frame && work && work.width > 0 && work.height > 0 &&
            frame.width >= work.width - 16 && frame.height >= work.height - 16)
            return true;
    }
    return false;
}

function isArwilandWindow(win) {
    const cls = (win?.get_wm_class?.() || '').toLowerCase();
    const inst = (win?.get_wm_class_instance?.() || '').toLowerCase();
    return cls === 'arwiland' || inst === 'arwiland';
}

export default class ArwilandWindowWatcherExtension extends Extension {
    enable() {
        this._dbusImpl = Gio.DBusExportedObject.wrapJSObject(DBUS_IFACE, this);
        this._dbusImpl.export(Gio.DBus.session, '/org/arwiland/WindowWatcher');
        this._busNameId = Gio.bus_own_name(
            Gio.BusType.SESSION,
            'org.arwiland.WindowWatcher',
            Gio.BusNameOwnerFlags.REPLACE,
            null,
            null,
            null
        );
    }

    disable() {
        if (this._dbusImpl) {
            this._dbusImpl.unexport();
            this._dbusImpl = null;
        }
        if (this._busNameId) {
            Gio.bus_unown_name(this._busNameId);
            this._busNameId = 0;
        }
    }

    IsMaximized() {
        try {
            if (Main.overview?.visible)
                return false;

            let win = global.display.get_focus_window();
            if (win && (isArwilandWindow(win) || win.is_override_redirect())) {
                const ws = global.workspace_manager.get_active_workspace();
                const wins = global.display.sort_windows_by_stacking(ws.list_windows());
                for (let i = wins.length - 1; i >= 0; i--) {
                    const candidate = wins[i];
                    if (!candidate || isArwilandWindow(candidate) || !isNormalPrimaryWindow(candidate))
                        continue;
                    return isWindowMaximized(candidate);
                }
                return false;
            }

            if (!win)
                return false;
            if (isWindowMaximized(win))
                return true;

            const parent = win.get_transient_for?.();
            if (parent && isWindowMaximized(parent))
                return true;

            return false;
        } catch (_e) {
            return false;
        }
    }
}
