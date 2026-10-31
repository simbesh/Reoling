#!/usr/bin/env bash
set -euo pipefail

reoling_repo=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
cd "$reoling_repo"
export RUST_MIN_STACK="${RUST_MIN_STACK:-16777216}"
if [[ -d "$reoling_repo/target/gst-gtk4" ]]; then
    export GST_PLUGIN_PATH="$reoling_repo/target/gst-gtk4${GST_PLUGIN_PATH:+:$GST_PLUGIN_PATH}"
fi

cargo test --release --locked

reoling_test_dir=$(mktemp -d -t reoling-check.XXXXXX)
trap 'rm -rf -- "$reoling_test_dir"' EXIT
reoling_case=0
for reoling_test in \
    ui::zoom_picture::tests::widget_renders_and_resets \
    ui::sidebar::status_tests::live_icons_follow_channels_and_connection_lifetimes \
    ui::multi_view::tests::layout_controls_save_restore_and_clear_only_one_tile \
    ui::multi_view::tests::quality_handoff_keeps_live_video_until_replacement_is_drawable \
    ui::multi_view::tests::layout_changes_preserve_streams_and_only_stop_removed_cameras \
    ui::main_window::tests::unified_live_layouts_route_controls_and_restore_camera_order \
    ui::playback_page::tests::default_playback_waits_for_both_answers_and_respects_manual_seeks \
    ui::playback_timeline::tests::raised_badges_render_and_click_their_own_event
do
    reoling_case=$((reoling_case + 1))
    mkdir -p "$reoling_test_dir/$reoling_case/config" "$reoling_test_dir/$reoling_case/data"
    XDG_CONFIG_HOME="$reoling_test_dir/$reoling_case/config" \
    XDG_DATA_HOME="$reoling_test_dir/$reoling_case/data" \
        cargo test --release --locked --bin reoling "$reoling_test" -- --ignored --exact
done
