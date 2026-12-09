// Input textures contain float premultiplied RGBA in the primitive's color space.
@group(0) @binding(0) var a_image: texture_2d<f32>;
@group(0) @binding(1) var b_image: texture_2d<f32>;
@group(0) @binding(2) var output_image: texture_storage_2d<rgba32float,write>;
@group(0) @binding(3) var<storage,read_write> packed: array<u32>;
@group(0) @binding(4) var<storage,read> args: array<f32>;

fn read_a(p:vec2<i32>) -> vec4<f32> {
    if any(p<vec2<i32>(0)) || any(p>=vec2<i32>(textureDimensions(a_image))) {return vec4<f32>(0);}
    return textureLoad(a_image,p,0);
}
fn curve(v:f32, index:u32)->f32 {
    let off=u32(args[1u+index]);
    let kind=u32(args[off]);
    let count=u32(args[off+1u]);
    let value=clamp(v,0.0,1.0);
    switch kind {
        case 1u: {
            let x=value*f32(count-1u);
            let i=u32(x);
            return mix(args[off+2u+i],args[off+2u+min(i+1u,count-1u)],fract(x));
        }
        case 2u: {return args[off+2u+min(u32(value*f32(count)),count-1u)];}
        case 3u: {return args[off+2u]*value+args[off+3u];}
        case 4u: {return args[off+2u]*pow(value,args[off+3u])+args[off+4u];}
        default: {return value;}
    }
}
fn color_space(c:vec3<f32>, linear:bool) -> vec3<f32> {
    if linear {return select(pow((c+0.055)/1.055,vec3<f32>(2.4)),c/12.92,c<=vec3<f32>(0.04045));}
    return select(1.055*pow(max(c,vec3<f32>(0.0)),vec3<f32>(1.0/2.4))-0.055,c*12.92,c<=vec3<f32>(0.0031308));
}
fn values(i:u32)->vec4<f32> {return vec4<f32>(args[i],args[i+1u],args[i+2u],args[i+3u]);}
fn primitive(op:u32,p:vec2<i32>)->vec4<f32> {
    let a=read_a(p);
    switch op {
        case 0u: { // Import packed layer crop.
            let q=vec2<u32>(p)+vec2<u32>(vec2<f32>(args[1],args[2]));
            return unpack4x8unorm(packed[q.y*u32(args[3])+q.x]);
        }
        case 2u: {return vec4<f32>(0.0,0.0,0.0,a.a);}
        case 3u: {return vec4<f32>(color_space(a.rgb/max(a.a,1e-30),args[1]>0.0)*a.a,a.a);}
        case 4u: {return values(1u);}
        case 5u: {
            let at=vec2<f32>(p)-vec2<f32>(args[1],args[2]);
            let q=vec2<i32>(floor(at)); let f=fract(at);
            return mix(mix(read_a(q),read_a(q+vec2<i32>(1,0)),f.x),
                       mix(read_a(q+vec2<i32>(0,1)),read_a(q+vec2<i32>(1,1)),f.x),f.y);
        }
        case 6u: {return svg_blend(a,textureLoad(b_image,p,0),u32(args[1]));}
        case 7u: {
            let b=textureLoad(b_image,p,0);
            switch u32(args[1]) {
                case 1u: {return a*b.a;}
                case 2u: {return a*(1.0-b.a);}
                case 3u: {return a*b.a+b*(1.0-a.a);}
                case 4u: {return a*(1.0-b.a)+b*(1.0-a.a);}
                case 5u: {return min(vec4<f32>(1.0),a+b);}
                case 6u: {
                    let v=args[2]*a*b+args[3]*a+args[4]*b+args[5];
                    let k=clamp(select(vec4<f32>(0),v,v==v),vec4<f32>(0),vec4<f32>(1));
                    return vec4<f32>(min(k.rgb,vec3<f32>(k.a)),k.a);
                }
                default: {return a+b*(1.0-a.a);}
            }
        }
        case 8u: {
            let straight=vec4<f32>(a.rgb/max(a.a,1e-30),a.a);
            var out:vec4<f32>;
            for(var i=0u;i<4u;i++){
                let at=1u+5u*i;
                let value=dot(values(at),straight)+args[at+4u];
                out[i]=clamp(select(0.0,value,value==value),0.0,1.0);
            }
            return vec4<f32>(out.rgb*out.a,out.a);
        }
        case 9u: {
            let rgb=a.rgb/max(a.a,1e-30);
            let v=clamp(vec4<f32>(curve(rgb.r,0u),curve(rgb.g,1u),curve(rgb.b,2u),curve(a.a,3u)),vec4<f32>(0),vec4<f32>(1));
            return vec4<f32>(v.rgb*v.a,v.a);
        }
        case 10u: {return values(1u)*a.a;}
        case 11u: {
            if any(p<vec2<i32>(vec2<f32>(args[1],args[2]))) || any(p>=vec2<i32>(vec2<f32>(args[3],args[4]))){
                return vec4<f32>(0);
            }
            return a;
        }
        case 12u: {
            let axis=vec2<i32>(vec2<f32>(args[1],args[2]));
            let radius=i32(args[3]); var sum=vec4<f32>(0);
            for(var k= -radius;k<=radius;k++){sum+=read_a(p+k*axis)*args[4u+u32(k+radius)];}
            return sum;
        }
        case 13u: {return a+read_a(p-vec2<i32>(vec2<f32>(args[1],args[2])));} // Parallel prefix sum.
        case 14u: {
            let axis=vec2<i32>(vec2<f32>(args[1],args[2]));
            let end=min(p+axis*i32(args[4]),vec2<i32>(textureDimensions(a_image))-1);
            return (read_a(end)-read_a(p-axis*(i32(args[3])+1)))/(args[3]+args[4]+1.0);
        }
        case 15u: {
            let delta=vec2<i32>(vec2<f32>(args[1],args[2]));
            let left=read_a(p-delta); let right=read_a(p+delta);
            if args[3]>0.0 {return max(a,max(left,right));}
            return min(a,min(left,right));
        }
        case 16u: {
            let axis=vec2<i32>(vec2<f32>(args[1],args[2]));
            let at=dot(p,axis);
            let length=dot(vec2<i32>(textureDimensions(a_image)),axis);
            var sum=vec4<f32>(0);
            for(var k=max(-i32(args[3]),-at); k<=min(i32(args[4]),length-1-at); k++) {
                sum+=textureLoad(a_image,p+axis*k,0);
            }
            return sum/(args[3]+args[4]+1.0);
        }
        default: {return a;}
    }
}
@compute @workgroup_size(8,8)
fn apply_filter(@builtin(global_invocation_id) id:vec3<u32>) {
    let op=u32(args[0]); let p=vec2<i32>(id.xy);
    if op==1u {
        if any(id.xy>=textureDimensions(a_image)){return;}
        let q=id.xy+vec2<u32>(vec2<f32>(args[1],args[2]));
        let a=read_a(p);
        packed[q.y*u32(args[3])+q.x]=pack4x8unorm(clamp(a,vec4<f32>(0),vec4<f32>(clamp(a.a,0.0,1.0))));
    } else if all(id.xy<textureDimensions(output_image)){
        textureStore(output_image,p,primitive(op,p));
    }
}
