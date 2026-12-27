//!HOOK OUTPUT
//!BIND HOOKED
//!DESC Anuvox: crisper edges
// What sets a point apart from the eight around it is raised, but hardly beyond the brightest
// and darkest of them, so that no bright lines appear beside edges. An enlarged picture is
// softer, so there it looks further around.
vec4 hook() {
    const vec3 light = vec3(0.2126, 0.7152, 0.0722);
    float reach = clamp(target_size.y / input_size.y * 0.7, 1.0, 2.0);
    vec4 color = HOOKED_tex(HOOKED_pos);
    float here = dot(color.rgb, light);
    float around = 0.0, low = here, high = here;
    for (int y = -1; y <= 1; y++) {
        for (int x = -1; x <= 1; x++) {
            if (x == 0 && y == 0)
                continue;
            float there = dot(HOOKED_texOff(vec2(float(x), float(y)) * reach).rgb, light);
            around += there * (x == 0 || y == 0 ? 0.15 : 0.1);
            low = min(low, there);
            high = max(high, there);
        }
    }
    float to = clamp(here + (here - around) * 0.9, low - 0.015, high + 0.015);
    return vec4(clamp(color.rgb + (to - here), 0.0, 1.0), color.a);
}
