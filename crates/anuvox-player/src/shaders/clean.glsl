//!HOOK LUMA
//!BIND HOOKED
//!DESC Anuvox: less noise
// Each point becomes the mean of its neighbours that are nearly as bright: grain and the
// marks of strong compression go, edges stay.
vec4 hook() {
    float here = HOOKED_tex(HOOKED_pos).x;
    float sum = here, all = 1.0;
    for (int y = -2; y <= 2; y++) {
        for (int x = -2; x <= 2; x++) {
            float far = float(x * x + y * y);
            if (far == 0.0 || far > 5.0)
                continue;
            float there = HOOKED_texOff(vec2(float(x), float(y))).x;
            float other = (there - here) / 0.035;
            float weight = exp(-far * 0.22 - other * other);
            sum += there * weight;
            all += weight;
        }
    }
    return vec4(sum / all, 0.0, 0.0, 1.0);
}
