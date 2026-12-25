// Згенеровано `scripts/wayland-tables.py`. Руками не міняти.

use super::wire::Arg::{Bytes, Fd, New, Object, Word};
use super::wire::{Interface, ends, says};

/// Глобальні об'єкти, які бачить UI-процес. Решти для нього немає.
pub(crate) static GLOBALS: &[&Interface] = &[
    &ORG_KDE_KWIN_SERVER_DECORATION_MANAGER,
    &WL_COMPOSITOR,
    &WL_DATA_DEVICE_MANAGER,
    &WL_OUTPUT,
    &WL_SEAT,
    &WL_SHM,
    &WL_SUBCOMPOSITOR,
    &WP_CURSOR_SHAPE_MANAGER_V1,
    &WP_FRACTIONAL_SCALE_MANAGER_V1,
    &WP_LINUX_DRM_SYNCOBJ_MANAGER_V1,
    &WP_PRESENTATION,
    &WP_VIEWPORTER,
    &XDG_WM_BASE,
    &ZWP_LINUX_DMABUF_V1,
    &ZWP_POINTER_GESTURES_V1,
    &ZWP_PRIMARY_SELECTION_DEVICE_MANAGER_V1,
    &ZWP_TABLET_MANAGER_V2,
    &ZWP_TEXT_INPUT_MANAGER_V3,
    &ZXDG_OUTPUT_MANAGER_V1,
];

pub(crate) static ORG_KDE_KWIN_SERVER_DECORATION: Interface = Interface {
    name: "org_kde_kwin_server_decoration",
    version: 1,
    requests: &[
        ends(1, &[]), // release
        says(1, &[Word]), // request_mode
    ],
    events: &[
        says(1, &[Word]), // mode
    ],
};

pub(crate) static ORG_KDE_KWIN_SERVER_DECORATION_MANAGER: Interface = Interface {
    name: "org_kde_kwin_server_decoration_manager",
    version: 1,
    requests: &[
        says(1, &[New(&ORG_KDE_KWIN_SERVER_DECORATION), Object]), // create
    ],
    events: &[
        says(1, &[Word]), // default_mode
    ],
};

pub(crate) static WL_BUFFER: Interface = Interface {
    name: "wl_buffer",
    version: 1,
    requests: &[
        ends(1, &[]), // destroy
    ],
    events: &[
        says(1, &[]), // release
    ],
};

pub(crate) static WL_CALLBACK: Interface = Interface {
    name: "wl_callback",
    version: 1,
    requests: &[],
    events: &[
        ends(1, &[Word]), // done
    ],
};

pub(crate) static WL_COMPOSITOR: Interface = Interface {
    name: "wl_compositor",
    version: 6,
    requests: &[
        says(1, &[New(&WL_SURFACE)]), // create_surface
        says(1, &[New(&WL_REGION)]), // create_region
        ends(7, &[]), // release
    ],
    events: &[],
};

pub(crate) static WL_DATA_DEVICE: Interface = Interface {
    name: "wl_data_device",
    version: 3,
    requests: &[
        says(1, &[Object, Object, Object, Word]), // start_drag
        says(1, &[Object, Word]), // set_selection
        ends(2, &[]), // release
    ],
    events: &[
        says(1, &[New(&WL_DATA_OFFER)]), // data_offer
        says(1, &[Word, Object, Word, Word, Object]), // enter
        says(1, &[]), // leave
        says(1, &[Word, Word, Word]), // motion
        says(1, &[]), // drop
        says(1, &[Object]), // selection
    ],
};

pub(crate) static WL_DATA_DEVICE_MANAGER: Interface = Interface {
    name: "wl_data_device_manager",
    version: 3,
    requests: &[
        says(1, &[New(&WL_DATA_SOURCE)]), // create_data_source
        says(1, &[New(&WL_DATA_DEVICE), Object]), // get_data_device
        ends(4, &[]), // release
    ],
    events: &[],
};

pub(crate) static WL_DATA_OFFER: Interface = Interface {
    name: "wl_data_offer",
    version: 3,
    requests: &[
        says(1, &[Word, Bytes]), // accept
        says(1, &[Bytes, Fd]), // receive
        ends(1, &[]), // destroy
        says(3, &[]), // finish
        says(3, &[Word, Word]), // set_actions
    ],
    events: &[
        says(1, &[Bytes]), // offer
        says(3, &[Word]), // source_actions
        says(3, &[Word]), // action
    ],
};

pub(crate) static WL_DATA_SOURCE: Interface = Interface {
    name: "wl_data_source",
    version: 3,
    requests: &[
        says(1, &[Bytes]), // offer
        ends(1, &[]), // destroy
        says(3, &[Word]), // set_actions
    ],
    events: &[
        says(1, &[Bytes]), // target
        says(1, &[Bytes, Fd]), // send
        says(1, &[]), // cancelled
        says(3, &[]), // dnd_drop_performed
        says(3, &[]), // dnd_finished
        says(3, &[Word]), // action
    ],
};

pub(crate) static WL_DISPLAY: Interface = Interface {
    name: "wl_display",
    version: 1,
    requests: &[
        says(1, &[New(&WL_CALLBACK)]), // sync
        says(1, &[New(&WL_REGISTRY)]), // get_registry
    ],
    events: &[
        says(1, &[Object, Word, Bytes]), // error
        says(1, &[Word]), // delete_id
    ],
};

pub(crate) static WL_KEYBOARD: Interface = Interface {
    name: "wl_keyboard",
    version: 9,
    requests: &[
        ends(3, &[]), // release
    ],
    events: &[
        says(1, &[Word, Fd, Word]), // keymap
        says(1, &[Word, Object, Bytes]), // enter
        says(1, &[Word, Object]), // leave
        says(1, &[Word, Word, Word, Word]), // key
        says(1, &[Word, Word, Word, Word, Word]), // modifiers
        says(4, &[Word, Word]), // repeat_info
    ],
};

pub(crate) static WL_OUTPUT: Interface = Interface {
    name: "wl_output",
    version: 4,
    requests: &[
        ends(3, &[]), // release
    ],
    events: &[
        says(1, &[Word, Word, Word, Word, Word, Bytes, Bytes, Word]), // geometry
        says(1, &[Word, Word, Word, Word]), // mode
        says(2, &[]), // done
        says(2, &[Word]), // scale
        says(4, &[Bytes]), // name
        says(4, &[Bytes]), // description
    ],
};

pub(crate) static WL_POINTER: Interface = Interface {
    name: "wl_pointer",
    version: 9,
    requests: &[
        says(1, &[Word, Object, Word, Word]), // set_cursor
        ends(3, &[]), // release
    ],
    events: &[
        says(1, &[Word, Object, Word, Word]), // enter
        says(1, &[Word, Object]), // leave
        says(1, &[Word, Word, Word]), // motion
        says(1, &[Word, Word, Word, Word]), // button
        says(1, &[Word, Word, Word]), // axis
        says(5, &[]), // frame
        says(5, &[Word]), // axis_source
        says(5, &[Word, Word]), // axis_stop
        says(5, &[Word, Word]), // axis_discrete
        says(8, &[Word, Word]), // axis_value120
        says(9, &[Word, Word]), // axis_relative_direction
        says(11, &[Word, Word]), // warp
    ],
};

pub(crate) static WL_REGION: Interface = Interface {
    name: "wl_region",
    version: 6,
    requests: &[
        ends(1, &[]), // destroy
        says(1, &[Word, Word, Word, Word]), // add
        says(1, &[Word, Word, Word, Word]), // subtract
    ],
    events: &[],
};

pub(crate) static WL_REGISTRY: Interface = Interface {
    name: "wl_registry",
    version: 1,
    requests: &[
        says(1, &[]), // bind
    ],
    events: &[
        says(1, &[Word, Bytes, Word]), // global
        says(1, &[Word]), // global_remove
    ],
};

pub(crate) static WL_SEAT: Interface = Interface {
    name: "wl_seat",
    version: 9,
    requests: &[
        says(1, &[New(&WL_POINTER)]), // get_pointer
        says(1, &[New(&WL_KEYBOARD)]), // get_keyboard
        says(1, &[New(&WL_TOUCH)]), // get_touch
        ends(5, &[]), // release
    ],
    events: &[
        says(1, &[Word]), // capabilities
        says(2, &[Bytes]), // name
    ],
};

pub(crate) static WL_SHM: Interface = Interface {
    name: "wl_shm",
    version: 2,
    requests: &[
        says(1, &[New(&WL_SHM_POOL), Fd, Word]), // create_pool
        ends(2, &[]), // release
    ],
    events: &[
        says(1, &[Word]), // format
    ],
};

pub(crate) static WL_SHM_POOL: Interface = Interface {
    name: "wl_shm_pool",
    version: 2,
    requests: &[
        says(1, &[New(&WL_BUFFER), Word, Word, Word, Word, Word]), // create_buffer
        ends(1, &[]), // destroy
        says(1, &[Word]), // resize
    ],
    events: &[],
};

pub(crate) static WL_SUBCOMPOSITOR: Interface = Interface {
    name: "wl_subcompositor",
    version: 1,
    requests: &[
        ends(1, &[]), // destroy
        says(1, &[New(&WL_SUBSURFACE), Object, Object]), // get_subsurface
    ],
    events: &[],
};

pub(crate) static WL_SUBSURFACE: Interface = Interface {
    name: "wl_subsurface",
    version: 1,
    requests: &[
        ends(1, &[]), // destroy
        says(1, &[Word, Word]), // set_position
        says(1, &[Object]), // place_above
        says(1, &[Object]), // place_below
        says(1, &[]), // set_sync
        says(1, &[]), // set_desync
    ],
    events: &[],
};

pub(crate) static WL_SURFACE: Interface = Interface {
    name: "wl_surface",
    version: 6,
    requests: &[
        ends(1, &[]), // destroy
        says(1, &[Object, Word, Word]), // attach
        says(1, &[Word, Word, Word, Word]), // damage
        says(1, &[New(&WL_CALLBACK)]), // frame
        says(1, &[Object]), // set_opaque_region
        says(1, &[Object]), // set_input_region
        says(1, &[]), // commit
        says(2, &[Word]), // set_buffer_transform
        says(3, &[Word]), // set_buffer_scale
        says(4, &[Word, Word, Word, Word]), // damage_buffer
        says(5, &[Word, Word]), // offset
        says(7, &[New(&WL_CALLBACK)]), // get_release
    ],
    events: &[
        says(1, &[Object]), // enter
        says(1, &[Object]), // leave
        says(6, &[Word]), // preferred_buffer_scale
        says(6, &[Word]), // preferred_buffer_transform
    ],
};

pub(crate) static WL_TOUCH: Interface = Interface {
    name: "wl_touch",
    version: 9,
    requests: &[
        ends(3, &[]), // release
    ],
    events: &[
        says(1, &[Word, Word, Object, Word, Word, Word]), // down
        says(1, &[Word, Word, Word]), // up
        says(1, &[Word, Word, Word, Word]), // motion
        says(1, &[]), // frame
        says(1, &[]), // cancel
        says(6, &[Word, Word, Word]), // shape
        says(6, &[Word, Word]), // orientation
    ],
};

pub(crate) static WP_CURSOR_SHAPE_DEVICE_V1: Interface = Interface {
    name: "wp_cursor_shape_device_v1",
    version: 1,
    requests: &[
        ends(1, &[]), // destroy
        says(1, &[Word, Word]), // set_shape
    ],
    events: &[],
};

pub(crate) static WP_CURSOR_SHAPE_MANAGER_V1: Interface = Interface {
    name: "wp_cursor_shape_manager_v1",
    version: 1,
    requests: &[
        ends(1, &[]), // destroy
        says(1, &[New(&WP_CURSOR_SHAPE_DEVICE_V1), Object]), // get_pointer
        says(1, &[New(&WP_CURSOR_SHAPE_DEVICE_V1), Object]), // get_tablet_tool_v2
    ],
    events: &[],
};

pub(crate) static WP_FRACTIONAL_SCALE_MANAGER_V1: Interface = Interface {
    name: "wp_fractional_scale_manager_v1",
    version: 1,
    requests: &[
        ends(1, &[]), // destroy
        says(1, &[New(&WP_FRACTIONAL_SCALE_V1), Object]), // get_fractional_scale
    ],
    events: &[],
};

pub(crate) static WP_FRACTIONAL_SCALE_V1: Interface = Interface {
    name: "wp_fractional_scale_v1",
    version: 1,
    requests: &[
        ends(1, &[]), // destroy
    ],
    events: &[
        says(1, &[Word]), // preferred_scale
    ],
};

pub(crate) static WP_LINUX_DRM_SYNCOBJ_MANAGER_V1: Interface = Interface {
    name: "wp_linux_drm_syncobj_manager_v1",
    version: 1,
    requests: &[
        ends(1, &[]), // destroy
        says(1, &[New(&WP_LINUX_DRM_SYNCOBJ_SURFACE_V1), Object]), // get_surface
        says(1, &[New(&WP_LINUX_DRM_SYNCOBJ_TIMELINE_V1), Fd]), // import_timeline
    ],
    events: &[],
};

pub(crate) static WP_LINUX_DRM_SYNCOBJ_SURFACE_V1: Interface = Interface {
    name: "wp_linux_drm_syncobj_surface_v1",
    version: 1,
    requests: &[
        ends(1, &[]), // destroy
        says(1, &[Object, Word, Word]), // set_acquire_point
        says(1, &[Object, Word, Word]), // set_release_point
    ],
    events: &[],
};

pub(crate) static WP_LINUX_DRM_SYNCOBJ_TIMELINE_V1: Interface = Interface {
    name: "wp_linux_drm_syncobj_timeline_v1",
    version: 1,
    requests: &[
        ends(1, &[]), // destroy
    ],
    events: &[],
};

pub(crate) static WP_PRESENTATION: Interface = Interface {
    name: "wp_presentation",
    version: 2,
    requests: &[
        ends(1, &[]), // destroy
        says(1, &[Object, New(&WP_PRESENTATION_FEEDBACK)]), // feedback
    ],
    events: &[
        says(1, &[Word]), // clock_id
    ],
};

pub(crate) static WP_PRESENTATION_FEEDBACK: Interface = Interface {
    name: "wp_presentation_feedback",
    version: 2,
    requests: &[],
    events: &[
        says(1, &[Object]), // sync_output
        ends(1, &[Word, Word, Word, Word, Word, Word, Word]), // presented
        ends(1, &[]), // discarded
    ],
};

pub(crate) static WP_VIEWPORT: Interface = Interface {
    name: "wp_viewport",
    version: 1,
    requests: &[
        ends(1, &[]), // destroy
        says(1, &[Word, Word, Word, Word]), // set_source
        says(1, &[Word, Word]), // set_destination
    ],
    events: &[],
};

pub(crate) static WP_VIEWPORTER: Interface = Interface {
    name: "wp_viewporter",
    version: 1,
    requests: &[
        ends(1, &[]), // destroy
        says(1, &[New(&WP_VIEWPORT), Object]), // get_viewport
    ],
    events: &[],
};

pub(crate) static XDG_POPUP: Interface = Interface {
    name: "xdg_popup",
    version: 6,
    requests: &[
        ends(1, &[]), // destroy
        says(1, &[Object, Word]), // grab
        says(3, &[Object, Word]), // reposition
    ],
    events: &[
        says(1, &[Word, Word, Word, Word]), // configure
        says(1, &[]), // popup_done
        says(3, &[Word]), // repositioned
    ],
};

pub(crate) static XDG_POSITIONER: Interface = Interface {
    name: "xdg_positioner",
    version: 6,
    requests: &[
        ends(1, &[]), // destroy
        says(1, &[Word, Word]), // set_size
        says(1, &[Word, Word, Word, Word]), // set_anchor_rect
        says(1, &[Word]), // set_anchor
        says(1, &[Word]), // set_gravity
        says(1, &[Word]), // set_constraint_adjustment
        says(1, &[Word, Word]), // set_offset
        says(3, &[]), // set_reactive
        says(3, &[Word, Word]), // set_parent_size
        says(3, &[Word]), // set_parent_configure
    ],
    events: &[],
};

pub(crate) static XDG_SURFACE: Interface = Interface {
    name: "xdg_surface",
    version: 6,
    requests: &[
        ends(1, &[]), // destroy
        says(1, &[New(&XDG_TOPLEVEL)]), // get_toplevel
        says(1, &[New(&XDG_POPUP), Object, Object]), // get_popup
        says(1, &[Word, Word, Word, Word]), // set_window_geometry
        says(1, &[Word]), // ack_configure
    ],
    events: &[
        says(1, &[Word]), // configure
    ],
};

pub(crate) static XDG_TOPLEVEL: Interface = Interface {
    name: "xdg_toplevel",
    version: 6,
    requests: &[
        ends(1, &[]), // destroy
        says(1, &[Object]), // set_parent
        says(1, &[Bytes]), // set_title
        says(1, &[Bytes]), // set_app_id
        says(1, &[Object, Word, Word, Word]), // show_window_menu
        says(1, &[Object, Word]), // move
        says(1, &[Object, Word, Word]), // resize
        says(1, &[Word, Word]), // set_max_size
        says(1, &[Word, Word]), // set_min_size
        says(1, &[]), // set_maximized
        says(1, &[]), // unset_maximized
        says(1, &[Object]), // set_fullscreen
        says(1, &[]), // unset_fullscreen
        says(1, &[]), // set_minimized
    ],
    events: &[
        says(1, &[Word, Word, Bytes]), // configure
        says(1, &[]), // close
        says(4, &[Word, Word]), // configure_bounds
        says(5, &[Bytes]), // wm_capabilities
    ],
};

pub(crate) static XDG_WM_BASE: Interface = Interface {
    name: "xdg_wm_base",
    version: 6,
    requests: &[
        ends(1, &[]), // destroy
        says(1, &[New(&XDG_POSITIONER)]), // create_positioner
        says(1, &[New(&XDG_SURFACE), Object]), // get_xdg_surface
        says(1, &[Word]), // pong
    ],
    events: &[
        says(1, &[Word]), // ping
    ],
};

pub(crate) static ZWP_LINUX_BUFFER_PARAMS_V1: Interface = Interface {
    name: "zwp_linux_buffer_params_v1",
    version: 5,
    requests: &[
        ends(1, &[]), // destroy
        says(1, &[Fd, Word, Word, Word, Word, Word]), // add
        says(1, &[Word, Word, Word, Word]), // create
        says(2, &[New(&WL_BUFFER), Word, Word, Word, Word]), // create_immed
        says(6, &[Bytes]), // set_sampling_device
    ],
    events: &[
        says(1, &[New(&WL_BUFFER)]), // created
        says(1, &[]), // failed
    ],
};

pub(crate) static ZWP_LINUX_DMABUF_FEEDBACK_V1: Interface = Interface {
    name: "zwp_linux_dmabuf_feedback_v1",
    version: 5,
    requests: &[
        ends(1, &[]), // destroy
    ],
    events: &[
        says(1, &[]), // done
        says(1, &[Fd, Word]), // format_table
        says(1, &[Bytes]), // main_device
        says(1, &[]), // tranche_done
        says(1, &[Bytes]), // tranche_target_device
        says(1, &[Bytes]), // tranche_formats
        says(1, &[Word]), // tranche_flags
    ],
};

pub(crate) static ZWP_LINUX_DMABUF_V1: Interface = Interface {
    name: "zwp_linux_dmabuf_v1",
    version: 5,
    requests: &[
        ends(1, &[]), // destroy
        says(1, &[New(&ZWP_LINUX_BUFFER_PARAMS_V1)]), // create_params
        says(4, &[New(&ZWP_LINUX_DMABUF_FEEDBACK_V1)]), // get_default_feedback
        says(4, &[New(&ZWP_LINUX_DMABUF_FEEDBACK_V1), Object]), // get_surface_feedback
    ],
    events: &[
        says(1, &[Word]), // format
        says(3, &[Word, Word, Word]), // modifier
    ],
};

pub(crate) static ZWP_POINTER_GESTURE_HOLD_V1: Interface = Interface {
    name: "zwp_pointer_gesture_hold_v1",
    version: 3,
    requests: &[
        ends(3, &[]), // destroy
    ],
    events: &[
        says(3, &[Word, Word, Object, Word]), // begin
        says(3, &[Word, Word, Word]), // end
    ],
};

pub(crate) static ZWP_POINTER_GESTURE_PINCH_V1: Interface = Interface {
    name: "zwp_pointer_gesture_pinch_v1",
    version: 3,
    requests: &[
        ends(1, &[]), // destroy
    ],
    events: &[
        says(1, &[Word, Word, Object, Word]), // begin
        says(1, &[Word, Word, Word, Word, Word]), // update
        says(1, &[Word, Word, Word]), // end
    ],
};

pub(crate) static ZWP_POINTER_GESTURE_SWIPE_V1: Interface = Interface {
    name: "zwp_pointer_gesture_swipe_v1",
    version: 3,
    requests: &[
        ends(1, &[]), // destroy
    ],
    events: &[
        says(1, &[Word, Word, Object, Word]), // begin
        says(1, &[Word, Word, Word]), // update
        says(1, &[Word, Word, Word]), // end
    ],
};

pub(crate) static ZWP_POINTER_GESTURES_V1: Interface = Interface {
    name: "zwp_pointer_gestures_v1",
    version: 3,
    requests: &[
        says(1, &[New(&ZWP_POINTER_GESTURE_SWIPE_V1), Object]), // get_swipe_gesture
        says(1, &[New(&ZWP_POINTER_GESTURE_PINCH_V1), Object]), // get_pinch_gesture
        ends(2, &[]), // release
        says(3, &[New(&ZWP_POINTER_GESTURE_HOLD_V1), Object]), // get_hold_gesture
    ],
    events: &[],
};

pub(crate) static ZWP_PRIMARY_SELECTION_DEVICE_MANAGER_V1: Interface = Interface {
    name: "zwp_primary_selection_device_manager_v1",
    version: 1,
    requests: &[
        says(1, &[New(&ZWP_PRIMARY_SELECTION_SOURCE_V1)]), // create_source
        says(1, &[New(&ZWP_PRIMARY_SELECTION_DEVICE_V1), Object]), // get_device
        ends(1, &[]), // destroy
    ],
    events: &[],
};

pub(crate) static ZWP_PRIMARY_SELECTION_DEVICE_V1: Interface = Interface {
    name: "zwp_primary_selection_device_v1",
    version: 1,
    requests: &[
        says(1, &[Object, Word]), // set_selection
        ends(1, &[]), // destroy
    ],
    events: &[
        says(1, &[New(&ZWP_PRIMARY_SELECTION_OFFER_V1)]), // data_offer
        says(1, &[Object]), // selection
    ],
};

pub(crate) static ZWP_PRIMARY_SELECTION_OFFER_V1: Interface = Interface {
    name: "zwp_primary_selection_offer_v1",
    version: 1,
    requests: &[
        says(1, &[Bytes, Fd]), // receive
        ends(1, &[]), // destroy
    ],
    events: &[
        says(1, &[Bytes]), // offer
    ],
};

pub(crate) static ZWP_PRIMARY_SELECTION_SOURCE_V1: Interface = Interface {
    name: "zwp_primary_selection_source_v1",
    version: 1,
    requests: &[
        says(1, &[Bytes]), // offer
        ends(1, &[]), // destroy
    ],
    events: &[
        says(1, &[Bytes, Fd]), // send
        says(1, &[]), // cancelled
    ],
};

pub(crate) static ZWP_TABLET_MANAGER_V2: Interface = Interface {
    name: "zwp_tablet_manager_v2",
    version: 1,
    requests: &[
        says(1, &[New(&ZWP_TABLET_SEAT_V2), Object]), // get_tablet_seat
        ends(1, &[]), // destroy
    ],
    events: &[],
};

pub(crate) static ZWP_TABLET_PAD_DIAL_V2: Interface = Interface {
    name: "zwp_tablet_pad_dial_v2",
    version: 1,
    requests: &[
        says(1, &[Bytes, Word]), // set_feedback
        ends(1, &[]), // destroy
    ],
    events: &[
        says(1, &[Word]), // delta
        says(1, &[Word]), // frame
    ],
};

pub(crate) static ZWP_TABLET_PAD_GROUP_V2: Interface = Interface {
    name: "zwp_tablet_pad_group_v2",
    version: 1,
    requests: &[
        ends(1, &[]), // destroy
    ],
    events: &[
        says(1, &[Bytes]), // buttons
        says(1, &[New(&ZWP_TABLET_PAD_RING_V2)]), // ring
        says(1, &[New(&ZWP_TABLET_PAD_STRIP_V2)]), // strip
        says(1, &[Word]), // modes
        says(1, &[]), // done
        says(1, &[Word, Word, Word]), // mode_switch
        says(2, &[New(&ZWP_TABLET_PAD_DIAL_V2)]), // dial
    ],
};

pub(crate) static ZWP_TABLET_PAD_RING_V2: Interface = Interface {
    name: "zwp_tablet_pad_ring_v2",
    version: 1,
    requests: &[
        says(1, &[Bytes, Word]), // set_feedback
        ends(1, &[]), // destroy
    ],
    events: &[
        says(1, &[Word]), // source
        says(1, &[Word]), // angle
        says(1, &[]), // stop
        says(1, &[Word]), // frame
    ],
};

pub(crate) static ZWP_TABLET_PAD_STRIP_V2: Interface = Interface {
    name: "zwp_tablet_pad_strip_v2",
    version: 1,
    requests: &[
        says(1, &[Bytes, Word]), // set_feedback
        ends(1, &[]), // destroy
    ],
    events: &[
        says(1, &[Word]), // source
        says(1, &[Word]), // position
        says(1, &[]), // stop
        says(1, &[Word]), // frame
    ],
};

pub(crate) static ZWP_TABLET_PAD_V2: Interface = Interface {
    name: "zwp_tablet_pad_v2",
    version: 1,
    requests: &[
        says(1, &[Word, Bytes, Word]), // set_feedback
        ends(1, &[]), // destroy
    ],
    events: &[
        says(1, &[New(&ZWP_TABLET_PAD_GROUP_V2)]), // group
        says(1, &[Bytes]), // path
        says(1, &[Word]), // buttons
        says(1, &[]), // done
        says(1, &[Word, Word, Word]), // button
        says(1, &[Word, Object, Object]), // enter
        says(1, &[Word, Object]), // leave
        says(1, &[]), // removed
    ],
};

pub(crate) static ZWP_TABLET_SEAT_V2: Interface = Interface {
    name: "zwp_tablet_seat_v2",
    version: 1,
    requests: &[
        ends(1, &[]), // destroy
    ],
    events: &[
        says(1, &[New(&ZWP_TABLET_V2)]), // tablet_added
        says(1, &[New(&ZWP_TABLET_TOOL_V2)]), // tool_added
        says(1, &[New(&ZWP_TABLET_PAD_V2)]), // pad_added
    ],
};

pub(crate) static ZWP_TABLET_TOOL_V2: Interface = Interface {
    name: "zwp_tablet_tool_v2",
    version: 1,
    requests: &[
        says(1, &[Word, Object, Word, Word]), // set_cursor
        ends(1, &[]), // destroy
    ],
    events: &[
        says(1, &[Word]), // type
        says(1, &[Word, Word]), // hardware_serial
        says(1, &[Word, Word]), // hardware_id_wacom
        says(1, &[Word]), // capability
        says(1, &[]), // done
        says(1, &[]), // removed
        says(1, &[Word, Object, Object]), // proximity_in
        says(1, &[]), // proximity_out
        says(1, &[Word]), // down
        says(1, &[]), // up
        says(1, &[Word, Word]), // motion
        says(1, &[Word]), // pressure
        says(1, &[Word]), // distance
        says(1, &[Word, Word]), // tilt
        says(1, &[Word]), // rotation
        says(1, &[Word]), // slider
        says(1, &[Word, Word]), // wheel
        says(1, &[Word, Word, Word]), // button
        says(1, &[Word]), // frame
    ],
};

pub(crate) static ZWP_TABLET_V2: Interface = Interface {
    name: "zwp_tablet_v2",
    version: 1,
    requests: &[
        ends(1, &[]), // destroy
    ],
    events: &[
        says(1, &[Bytes]), // name
        says(1, &[Word, Word]), // id
        says(1, &[Bytes]), // path
        says(1, &[]), // done
        says(1, &[]), // removed
        says(2, &[Word]), // bustype
    ],
};

pub(crate) static ZWP_TEXT_INPUT_MANAGER_V3: Interface = Interface {
    name: "zwp_text_input_manager_v3",
    version: 1,
    requests: &[
        ends(1, &[]), // destroy
        says(1, &[New(&ZWP_TEXT_INPUT_V3), Object]), // get_text_input
    ],
    events: &[],
};

pub(crate) static ZWP_TEXT_INPUT_V3: Interface = Interface {
    name: "zwp_text_input_v3",
    version: 1,
    requests: &[
        ends(1, &[]), // destroy
        says(1, &[]), // enable
        says(1, &[]), // disable
        says(1, &[Bytes, Word, Word]), // set_surrounding_text
        says(1, &[Word]), // set_text_change_cause
        says(1, &[Word, Word]), // set_content_type
        says(1, &[Word, Word, Word, Word]), // set_cursor_rectangle
        says(1, &[]), // commit
        says(2, &[Bytes]), // set_available_actions
        says(2, &[]), // show_input_panel
        says(2, &[]), // hide_input_panel
    ],
    events: &[
        says(1, &[Object]), // enter
        says(1, &[Object]), // leave
        says(1, &[Bytes, Word, Word]), // preedit_string
        says(1, &[Bytes]), // commit_string
        says(1, &[Word, Word]), // delete_surrounding_text
        says(1, &[Word]), // done
        says(2, &[Word, Word]), // action
        says(2, &[Bytes]), // language
        says(2, &[Word, Word, Word]), // preedit_hint
    ],
};

pub(crate) static ZXDG_OUTPUT_MANAGER_V1: Interface = Interface {
    name: "zxdg_output_manager_v1",
    version: 3,
    requests: &[
        ends(1, &[]), // destroy
        says(1, &[New(&ZXDG_OUTPUT_V1), Object]), // get_xdg_output
    ],
    events: &[],
};

pub(crate) static ZXDG_OUTPUT_V1: Interface = Interface {
    name: "zxdg_output_v1",
    version: 3,
    requests: &[
        ends(1, &[]), // destroy
    ],
    events: &[
        says(1, &[Word, Word]), // logical_position
        says(1, &[Word, Word]), // logical_size
        says(1, &[]), // done
        says(2, &[Bytes]), // name
        says(2, &[Bytes]), // description
    ],
};
