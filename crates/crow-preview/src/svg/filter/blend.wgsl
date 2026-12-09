// Premultiplied input/output, with the blend function evaluated on straight color.
fn hard_light(s: f32, b: f32) -> f32 {
    return select(b + (2.0*s-1.0)*(1.0-b), 2.0*b*s, s <= 0.5);
}
fn blended_channel(s: f32, b: f32, mode: u32) -> f32 {
    switch mode {
        case 1u: { return s*b; }
        case 2u: { return s+b-s*b; }
        case 3u: { return hard_light(b,s); }
        case 4u: { return min(s,b); }
        case 5u: { return max(s,b); }
        case 6u: { if b == 0.0 {return 0.0;} if s >= 1.0 {return 1.0;} return min(1.0,b/(1.0-s)); }
        case 7u: { if b >= 1.0 {return 1.0;} if s <= 0.0 {return 0.0;} return 1.0-min(1.0,(1.0-b)/s); }
        case 8u: { return hard_light(s,b); }
        case 9u: {
            if s <= 0.5 { return b-(1.0-2.0*s)*b*(1.0-b); }
            let d=select(sqrt(b),((16.0*b-12.0)*b+4.0)*b,b<=0.25);
            return b+(2.0*s-1.0)*(d-b);
        }
        case 10u: {return abs(s-b);}
        case 11u: {return s+b-2.0*s*b;}
        default: {return s;}
    }
}
fn svg_blend(t: vec4<f32>, b: vec4<f32>, mode: u32) -> vec4<f32> {
    let cs=t.rgb/max(t.a,1e-30);
    let cb=b.rgb/max(b.a,1e-30);
    let mixed=vec3<f32>(blended_channel(cs.r,cb.r,mode), blended_channel(cs.g,cb.g,mode), blended_channel(cs.b,cb.b,mode));
    return vec4<f32>((1.0-b.a)*t.rgb+(1.0-t.a)*b.rgb+t.a*b.a*mixed,t.a+b.a-t.a*b.a);
}
