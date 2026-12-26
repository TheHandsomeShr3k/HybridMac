// The programs of HDR output (`WINMAC_HDR`, hdr.h). Only the lines of a string: hdr.h puts them behind the programs every present uses,
// whose fragments are ordinary functions there. So the ways to scale a picture and the look of the counter, the panels and the notice
// exist once, and here is only what turns their colours into light.
// PQ_IN: the plane holds PQ codes, not sRGB ones. SRGB_OUT: into an 8-bit sRGB picture, not into linear light.
@"constant bool PQ_IN [[function_constant(0)]];\n"
@"constant bool SRGB_OUT [[function_constant(1)]];\n"
@"struct HdrTable { float4 row[1024]; };\n"
// BT.709 light as BT.2020 light (ITU-R BT.2087) and back, by columns.
@"constant float3x3 WIDER = float3x3(float3(0.627403896, 0.069097289, 0.016391439), float3(0.329283038, 0.919540395, 0.088013308), float3(0.043313066, 0.011362316, 0.895595253));\n"
@"constant float3x3 NARROWER = float3x3(float3(1.660491002, -0.124550475, -0.018150763), float3(-0.587641139, 1.132899897, -0.100578898), float3(-0.072849863, -0.008349422, 1.118729661));\n"
// IEC 61966-2-1.
@"float3 light_of(float3 c) { return select(pow((c + 0.055) / 1.055, 2.4), c / 12.92, c <= 0.04045); }\n"
@"float3 code_of(float3 l) { return select(1.055 * pow(l, 1.0 / 2.4) - 0.055, l * 12.92, l <= 0.0031308); }\n"
// The brightest of the three colours says how much all of them are dimmed: highlights keep their hue.
@"float3 table_light(float3 code, constant HdrTable &t) {\n"
@"    float3 at = saturate(code) * 1023.0;\n"
@"    int3 i = min(int3(at), 1022);\n"
@"    float3 part = at - float3(i);\n"
@"    float3 light = mix(float3(t.row[i.x].x, t.row[i.y].x, t.row[i.z].x), float3(t.row[i.x + 1].x, t.row[i.y + 1].x, t.row[i.z + 1].x), part);\n"
@"    int most = at.x >= at.y ? (at.x >= at.z ? 0 : 2) : (at.y >= at.z ? 1 : 2);\n"
@"    float4 dim = mix(t.row[i[most]], t.row[i[most] + 1], part[most]);\n"
@"    return light * (SRGB_OUT ? dim.z : dim.y);\n"
@"}\n"
@"float3 shown(float3 code, constant HdrTable &t) {\n"
@"    float3 light = PQ_IN ? table_light(code, t) : WIDER * light_of(code);\n"
@"    return SRGB_OUT ? code_of(saturate(NARROWER * light)) : light;\n"
@"}\n"
@"fragment float4 hdr_nearest(V v [[stage_in]], texture2d<float> plane [[texture(0)]], constant HdrTable &t [[buffer(0)]]) {\n"
@"    return float4(shown(present_fragment(v, plane).rgb, t), 1);\n"
@"}\n"
@"fragment float4 hdr_linear(V v [[stage_in]], texture2d<float> plane [[texture(0)]], constant HdrTable &t [[buffer(0)]]) {\n"
@"    return float4(shown(present_linear_fragment(v, plane).rgb, t), 1);\n"
@"}\n"
@"fragment float4 hdr_shrink(V v [[stage_in]], texture2d<float> plane [[texture(0)]], constant HdrTable &t [[buffer(0)]]) {\n"
@"    return float4(shown(present_shrink_fragment(v, plane).rgb, t), 1);\n"
@"}\n"
// The interface: every texel becomes light first, then the four are added up, and the blending adds light as well.
OVERLAY_SUM_OF("overlay_light", ", constant HdrTable &t", "shown(texel.rgb, t)")
@"fragment float4 hdr_overlay(V v [[stage_in]], texture2d<float> plane [[texture(0)]], constant HdrTable &t [[buffer(0)]]) {\n"
@"    float4 sum = overlay_light(plane, v.uv, t);\n"
@"    return float4(sum.rgb / max(sum.a, 1e-5), sum.a);\n"
@"}\n"
// The bridge's own signs, drawn in sRGB values: their white is the Mac's white, whatever the picture behind them does.
@"fragment float4 hdr_hud(V v [[stage_in]], constant FpsHud &h [[buffer(0)]]) {\n"
@"    float4 c = fps_hud_fragment(v, h);\n"
@"    return float4(WIDER * light_of(c.rgb), c.a);\n"
@"}\n"
@"fragment float4 hdr_panel(V v [[stage_in]], texture2d<float> plane [[texture(0)]]) {\n"
@"    return float4(WIDER * light_of(panel_fragment(v, plane).rgb), 1);\n"
@"}\n"
@"fragment float4 hdr_notice(float4 at [[position]], constant W &w [[buffer(0)]], texture2d<float> a [[texture(0)]], texture2d<float> b [[texture(1)]]) {\n"
@"    float4 c = hinweis_f(at, w, a, b);\n"
@"    return float4(WIDER * light_of(c.rgb / max(c.a, 1e-5)) * c.a, c.a);\n"
@"}\n"
