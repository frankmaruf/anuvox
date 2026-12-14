import json, sys
rows = [json.loads(l) for l in open(sys.argv[1]) if l.strip()]
secs = float(sys.argv[2]) if len(sys.argv) > 2 else 30
print("| Toolkit | Scenario | UI fps | UI frame ms median / p95 / max | UI frames > 25 ms | mpv dropped frames | decoder drops | delayed frames | hwdec |")
print("| --- | --- | --- | --- | --- | --- | --- | --- | --- |")
for r in rows:
    if r["toolkit"] == "mpv-baseline":
        print(f"| plain mpv (vo=gpu-next) | {r['label']} | — | — | — | {r.get('frame_drop_count')} | {r.get('decoder_frame_drop_count')} | {r.get('vo_delayed_frame_count')} | {r.get('hwdec_current')} |")
    else:
        print(f"| {r['toolkit']} | {r['label']} | {r['ui_fps']} | {r['ui_dt_ms_median']} / {r['ui_dt_ms_p95']} / {r['ui_dt_ms_max']} | {r['ui_frames_over_25ms']} | {r['frame_drop_count']} | {r['decoder_frame_drop_count']} | {r['vo_delayed_frame_count']} | {r['hwdec']} |")
