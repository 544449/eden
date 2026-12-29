#version 450

// The client's FXAA pass: the anti-aliasing the client runs, NVIDIA FXAA 3.11's
// PC quality path at preset 12 with green as luma. Its settings are this
// file's, step for step: edge threshold 0.166, edge threshold minimum 0.0833,
// sub-pixel amount 0.75, the fixed factors 1/12, 0.5 and 0.25, and the search
// steps 1.0, 1.5, 2.0, 4.0 and 12.0. `rcp_frame` is one over the source's size.
// Every fetch is at level 0 of the one source; the result keeps the centre's
// green in alpha.

layout(location = 0) in vec2 uv;
layout(location = 0) out vec4 colour;

layout(set = 0, binding = 0) uniform sampler2D source;

layout(push_constant) uniform Push {
    vec2 rcp_frame;
} pc;

const float EDGE_THRESHOLD = 0.166;
const float EDGE_THRESHOLD_MIN = 0.0833;
const float SUBPIX = 0.75;
const float P0 = 1.0;
const float P1 = 1.5;
const float P2 = 2.0;
const float P3 = 4.0;
const float P4 = 12.0;

vec4 at(vec2 p) {
    return textureLod(source, p, 0.0);
}

float luma(vec2 p, vec2 o) {
    return textureLod(source, p + o * pc.rcp_frame, 0.0).y;
}

void main() {
    vec2 posM = uv;
    vec4 rgbyM = at(posM);
    float lumaM = rgbyM.y;
    float lumaS = luma(posM, vec2(0.0, 1.0));
    float lumaE = luma(posM, vec2(1.0, 0.0));
    float lumaN = luma(posM, vec2(0.0, -1.0));
    float lumaW = luma(posM, vec2(-1.0, 0.0));

    float maxSM = max(lumaS, lumaM);
    float minSM = min(lumaS, lumaM);
    float maxESM = max(lumaE, maxSM);
    float minESM = min(lumaE, minSM);
    float maxWN = max(lumaN, lumaW);
    float minWN = min(lumaN, lumaW);
    float rangeMax = max(maxWN, maxESM);
    float rangeMin = min(minWN, minESM);
    float range = rangeMax - rangeMin;
    if (range < max(EDGE_THRESHOLD_MIN, rangeMax * EDGE_THRESHOLD)) {
        colour = rgbyM;
        return;
    }

    float lumaNW = luma(posM, vec2(-1.0, -1.0));
    float lumaSE = luma(posM, vec2(1.0, 1.0));
    float lumaNE = luma(posM, vec2(1.0, -1.0));
    float lumaSW = luma(posM, vec2(-1.0, 1.0));

    float lumaNS = lumaN + lumaS;
    float lumaWE = lumaW + lumaE;
    float subpixRcpRange = 1.0 / range;
    float subpixNSWE = lumaNS + lumaWE;
    float edgeHorz1 = -2.0 * lumaM + lumaNS;
    float edgeVert1 = -2.0 * lumaM + lumaWE;
    float lumaNESE = lumaNE + lumaSE;
    float lumaNWNE = lumaNW + lumaNE;
    float edgeHorz2 = -2.0 * lumaE + lumaNESE;
    float edgeVert2 = -2.0 * lumaN + lumaNWNE;
    float lumaNWSW = lumaNW + lumaSW;
    float lumaSWSE = lumaSW + lumaSE;
    float edgeHorz4 = abs(edgeHorz1) * 2.0 + abs(edgeHorz2);
    float edgeVert4 = abs(edgeVert1) * 2.0 + abs(edgeVert2);
    float edgeHorz3 = -2.0 * lumaW + lumaNWSW;
    float edgeVert3 = -2.0 * lumaS + lumaSWSE;
    float edgeHorz = abs(edgeHorz3) + edgeHorz4;
    float edgeVert = abs(edgeVert3) + edgeVert4;
    float subpixNWSWNESE = lumaNWSW + lumaNESE;
    float lengthSign = pc.rcp_frame.x;
    bool horzSpan = edgeHorz >= edgeVert;
    float subpixA = subpixNSWE * 2.0 + subpixNWSWNESE;

    if (!horzSpan) {
        lumaN = lumaW;
        lumaS = lumaE;
    } else {
        lengthSign = pc.rcp_frame.y;
    }
    float subpixB = subpixA * (1.0 / 12.0) - lumaM;

    float gradientN = lumaN - lumaM;
    float gradientS = lumaS - lumaM;
    float lumaNN = lumaN + lumaM;
    float lumaSS = lumaS + lumaM;
    bool pairN = abs(gradientN) >= abs(gradientS);
    float gradient = max(abs(gradientN), abs(gradientS));
    if (pairN) {
        lengthSign = -lengthSign;
    }
    float subpixC = clamp(abs(subpixB) * subpixRcpRange, 0.0, 1.0);

    vec2 posB = posM;
    vec2 offNP;
    offNP.x = (!horzSpan) ? 0.0 : pc.rcp_frame.x;
    offNP.y = (horzSpan) ? 0.0 : pc.rcp_frame.y;
    if (!horzSpan) {
        posB.x += lengthSign * 0.5;
    }
    if (horzSpan) {
        posB.y += lengthSign * 0.5;
    }

    vec2 posN = posB - offNP * P0;
    vec2 posP = posB + offNP * P0;
    float subpixD = -2.0 * subpixC + 3.0;
    float lumaEndN = at(posN).y;
    float subpixE = subpixC * subpixC;
    float lumaEndP = at(posP).y;

    if (!pairN) {
        lumaNN = lumaSS;
    }
    float gradientScaled = gradient * 0.25;
    float lumaMM = lumaM - lumaNN * 0.5;
    float subpixF = subpixD * subpixE;
    bool lumaMLTZero = lumaMM < 0.0;

    lumaEndN -= lumaNN * 0.5;
    lumaEndP -= lumaNN * 0.5;
    bool doneN = abs(lumaEndN) >= gradientScaled;
    bool doneP = abs(lumaEndP) >= gradientScaled;
    if (!doneN) {
        posN -= offNP * P1;
    }
    if (!doneP) {
        posP += offNP * P1;
    }

    // The program's three nested steps (2.0, 4.0, 12.0), each taken only
    // while an end is still open.
    float steps[3] = float[3](P2, P3, P4);
    for (int i = 0; i < 3; i++) {
        if (doneN && doneP) {
            break;
        }
        if (!doneN) {
            lumaEndN = at(posN).y - lumaNN * 0.5;
        }
        if (!doneP) {
            lumaEndP = at(posP).y - lumaNN * 0.5;
        }
        doneN = abs(lumaEndN) >= gradientScaled;
        doneP = abs(lumaEndP) >= gradientScaled;
        if (!doneN) {
            posN -= offNP * steps[i];
        }
        if (!doneP) {
            posP += offNP * steps[i];
        }
    }

    float dstN = posM.x - posN.x;
    float dstP = posP.x - posM.x;
    if (!horzSpan) {
        dstN = posM.y - posN.y;
        dstP = posP.y - posM.y;
    }
    bool goodSpanN = (lumaEndN < 0.0) != lumaMLTZero;
    float spanLength = dstP + dstN;
    bool goodSpanP = (lumaEndP < 0.0) != lumaMLTZero;
    float spanLengthRcp = 1.0 / spanLength;
    bool directionN = dstN < dstP;
    float dst = min(dstN, dstP);
    bool goodSpan = directionN ? goodSpanN : goodSpanP;
    float subpixG = subpixF * subpixF;
    float pixelOffset = dst * -spanLengthRcp + 0.5;
    float subpixH = subpixG * SUBPIX;
    float pixelOffsetGood = goodSpan ? pixelOffset : 0.0;
    float pixelOffsetSubpix = max(pixelOffsetGood, subpixH);
    if (!horzSpan) {
        posM.x += pixelOffsetSubpix * lengthSign;
    }
    if (horzSpan) {
        posM.y += pixelOffsetSubpix * lengthSign;
    }
    colour = vec4(at(posM).xyz, lumaM);
}
