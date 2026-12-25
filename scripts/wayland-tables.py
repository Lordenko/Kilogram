#!/usr/bin/env python3
"""Складає `crates/kg-platform-linux/src/window/tables.rs`: які повідомлення Wayland тримач вікна знає.

Тримач переписує номери об'єктів у кожному повідомленні, тож мусить знати, де вони в ньому. Чого
немає в `KNOWN`, того UI-процес не бачить зовсім (`AUDIT.md` S200), тож новий рядок там — це новий
дозвіл процесові, який показує чати.

    python3 scripts/wayland-tables.py            # переписати таблиці
    python3 scripts/wayland-tables.py --check    # лише звірити; 1 — застаріли

Описи беруться з пакетів Arch `wayland` і `wayland-protocols`; у CI їх немає, тож звіряє лише той,
хто міняє таблиці.
"""
import pathlib
import sys
import xml.etree.ElementTree as ET

ROOT = pathlib.Path(__file__).resolve().parent.parent
OUT = ROOT / "crates/kg-platform-linux/src/window/tables.rs"
PROTOCOLS = pathlib.Path("/usr/share/wayland-protocols")
# Глобальні об'єкти, які бачить UI, і найвища версія, з якою їх перевірено. Решту — віртуальну
# клавіатуру, знімки екрана, чужий буфер обміну, керування вікнами — тримач ховає.
KNOWN = {
    pathlib.Path("/usr/share/wayland/wayland.xml"): {
        "wl_compositor": 6, "wl_subcompositor": 1, "wl_shm": 2, "wl_output": 4, "wl_seat": 9,
        "wl_data_device_manager": 3,
    },
    PROTOCOLS / "stable/xdg-shell/xdg-shell.xml": {"xdg_wm_base": 6},
    PROTOCOLS / "stable/linux-dmabuf/linux-dmabuf-v1.xml": {"zwp_linux_dmabuf_v1": 5},
    PROTOCOLS / "stable/presentation-time/presentation-time.xml": {"wp_presentation": 2},
    PROTOCOLS / "stable/viewporter/viewporter.xml": {"wp_viewporter": 1},
    PROTOCOLS / "stable/tablet/tablet-v2.xml": {"zwp_tablet_manager_v2": 1},
    PROTOCOLS / "staging/cursor-shape/cursor-shape-v1.xml": {"wp_cursor_shape_manager_v1": 1},
    PROTOCOLS / "staging/fractional-scale/fractional-scale-v1.xml": {"wp_fractional_scale_manager_v1": 1},
    PROTOCOLS / "staging/linux-drm-syncobj/linux-drm-syncobj-v1.xml": {"wp_linux_drm_syncobj_manager_v1": 1},
    PROTOCOLS / "unstable/xdg-output/xdg-output-unstable-v1.xml": {"zxdg_output_manager_v1": 3},
    PROTOCOLS / "unstable/pointer-gestures/pointer-gestures-unstable-v1.xml": {"zwp_pointer_gestures_v1": 3},
    PROTOCOLS / "unstable/text-input/text-input-unstable-v3.xml": {"zwp_text_input_manager_v3": 1},
    PROTOCOLS / "unstable/primary-selection/primary-selection-unstable-v1.xml": {
        "zwp_primary_selection_device_manager_v1": 1},
}
# Протокол KDE в `wayland-protocols` не входить; саме за ним GTK 3 не малює власного заголовка.
KDE = """<protocol name="server_decoration">
  <interface name="org_kde_kwin_server_decoration_manager" version="1">
    <request name="create">
      <arg name="id" type="new_id" interface="org_kde_kwin_server_decoration"/>
      <arg name="surface" type="object" interface="wl_surface"/>
    </request>
    <event name="default_mode"><arg name="mode" type="uint"/></event>
  </interface>
  <interface name="org_kde_kwin_server_decoration" version="1">
    <request name="release" type="destructor"/>
    <request name="request_mode"><arg name="mode" type="uint"/></request>
    <event name="mode"><arg name="mode" type="uint"/></event>
  </interface>
</protocol>"""
WORDS = {"int": "Word", "uint": "Word", "fixed": "Word", "string": "Bytes", "array": "Bytes", "fd": "Fd",
         "object": "Object"}


def constant(name):
    return name.upper()


def argument(arg):
    kind = arg.get("type")
    if kind != "new_id":
        return WORDS[kind]
    interface = arg.get("interface")
    # Без інтерфейсу — лише `wl_registry.bind`, а його тримач розбирає сам.
    return f"New(&{constant(interface)})" if interface else None


def message(node):
    args = [argument(arg) for arg in node.findall("arg")]
    if None in args:
        args = []
    how = "ends" if node.get("type") == "destructor" else "says"
    return f"        {how}({node.get('since', '1')}, &[{', '.join(args)}]), // {node.get('name')}\n"


def table(node, version):
    name = node.get("name")
    def side(kind):
        rows = [message(m) for m in node.findall(kind)]
        return "&[\n" + "".join(rows) + "    ]" if rows else "&[]"
    return (f"pub(crate) static {constant(name)}: Interface = Interface {{\n    name: \"{name}\",\n"
            f"    version: {version},\n    requests: {side('request')},\n    events: {side('event')},\n}};\n")


def reach(interfaces, start):
    """Усе, що може створити цей об'єкт і створене ним."""
    todo, seen = [start], []
    while todo:
        name = todo.pop()
        if name in seen:
            continue
        seen.append(name)
        for arg in interfaces[name].iter("arg"):
            if arg.get("type") == "new_id" and arg.get("interface"):
                todo.append(arg.get("interface"))
    return seen


def build():
    protocols = [(ET.parse(path).getroot(), names) for path, names in KNOWN.items()]
    protocols.append((ET.fromstring(KDE), {"org_kde_kwin_server_decoration_manager": 1}))
    interfaces = {i.get("name"): i for root, _ in protocols for i in root.findall("interface")}
    globals_ = {name: version for _, names in protocols for name, version in names.items()}
    versions = {}
    for name, version in [("wl_display", 1), ("wl_registry", 1), *globals_.items()]:
        for reached in reach(interfaces, name):
            versions[reached] = max(versions.get(reached, 0), min(version, int(interfaces[reached].get("version"))))
    out = ["// Згенеровано `scripts/wayland-tables.py`. Руками не міняти.\n\nuse super::wire::Arg::{Bytes, Fd, New, Object, Word};\n",
           "use super::wire::{Interface, ends, says};\n\n",
           "/// Глобальні об'єкти, які бачить UI-процес. Решти для нього немає.\n",
           "pub(crate) static GLOBALS: &[&Interface] = &[\n",
           "".join(f"    &{constant(name)},\n" for name in sorted(globals_)), "];\n\n"]
    out += [table(interfaces[name], versions[name]) + "\n" for name in sorted(versions)]
    return "".join(out).rstrip("\n") + "\n"


def main():
    text = build()
    if "--check" in sys.argv[1:]:
        if OUT.read_text() != text:
            sys.exit("таблиці Wayland застаріли: python3 scripts/wayland-tables.py")
        return
    OUT.parent.mkdir(exist_ok=True)
    OUT.write_text(text)


if __name__ == "__main__":
    main()
