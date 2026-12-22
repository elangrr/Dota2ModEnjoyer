use crate::error::Result;
use crate::kv3::{Value, kind};
use crate::vpk::Archive;

pub(crate) const TEXTURE: &str = "materials/particle/particle_glow_01.vtex";

pub(crate) fn fallback(archive: &Archive, path: &str) -> Option<[u8; 4]> {
    let color = match path {
        "particles/econ/items/clinkz/clinkz_the_faith_of_the_avengers/clinkz_the_faith_of_the_avengers_back_ambient.vpcf" => [255, 91, 23, 140],
        "particles/econ/items/clinkz/clinkz_the_faith_of_the_avengers/clinkz_the_faith_of_the_avengers_bow_ambient.vpcf" => [255, 140, 32, 180],
        "particles/econ/items/clinkz/clinkz_the_faith_of_the_avengers/clinkz_the_faith_of_the_avengers_helmet_ambient.vpcf" => [255, 107, 26, 155],
        "particles/econ/items/meepo/crystal_scavenger/crystal_scavenger.vpcf" => [98, 215, 255, 185],
        _ => return None,
    };
    (!archive.contains(&format!("{path}_c")) && archive.contains(&format!("{TEXTURE}_c"))).then_some(color)
}

fn object<const N: usize>(fields: [(&str, Value); N]) -> Value {
    Value::Object(fields.into_iter().map(|(key, value)| (key.to_owned(), value)).collect())
}

fn objects(values: Vec<Value>) -> Value {
    Value::Typed(kind::SHORT_ARRAY, kind::OBJECT, values)
}

pub(crate) fn glow(color: [u8; 4]) -> Result<Vec<u8>> {
    let text = |s: &str| Value::String(Some(s.to_owned()));
    let int = |n| Value::Int(kind::INT32, n);
    let literal = |n| object([("m_nType", text("PF_TYPE_LITERAL")), ("m_flLiteralValue", Value::Double(n))]);
    let driver = object([("m_iAttachType", text("PATTACH_ABSORIGIN_FOLLOW")), ("m_entityName", text("self"))]);
    let config = object([("m_name", text("preview")), ("m_drivers", objects(vec![driver]))]);
    let emit = object([("_class", text("C_OP_ContinuousEmitter")), ("m_flEmitRate", literal(18.0))]);
    let lifetime = object([("_class", text("C_INIT_InitFloat")), ("m_nOutputField", int(1)), ("m_InputValue", literal(0.45))]);
    let position = object([("_class", text("C_INIT_CreateOnModel"))]);
    let movement = object([("_class", text("C_OP_PositionLock"))]);
    let fade_in = object([("_class", text("C_OP_FadeInSimple")), ("m_flFadeInTime", Value::Double(0.2))]);
    let fade_out = object([("_class", text("C_OP_FadeOutSimple")), ("m_flFadeOutTime", Value::Double(0.8))]);
    let decay = object([("_class", text("C_OP_Decay"))]);
    let texture = object([("m_hTexture", Value::Marked(1, Box::new(text(TEXTURE))))]);
    let render = object([
        ("_class", text("C_OP_RenderSprites")),
        ("m_flOverbrightFactor", Value::Double(2.0)),
        ("m_nOutputBlendMode", text("PARTICLE_OUTPUT_BLEND_MODE_ADD")),
        ("m_vecTexturesInput", objects(vec![texture])),
    ]);
    let definition = object([
        ("_class", text("CParticleSystemDefinition")),
        ("m_nBehaviorVersion", int(12)),
        ("m_nMaxParticles", int(12)),
        ("m_bShouldHitboxesFallbackToRenderBounds", Value::Plain(kind::TRUE)),
        ("m_flConstantRadius", Value::Double(6.0)),
        ("m_ConstantColor", Value::Typed(kind::SHORT_ARRAY, kind::INT32, color.into_iter().map(|x| int(x.into())).collect())),
        ("m_controlPointConfigurations", objects(vec![config])),
        ("m_Emitters", objects(vec![emit])),
        ("m_Initializers", objects(vec![lifetime, position])),
        ("m_Operators", objects(vec![decay, movement, fade_in, fade_out])),
        ("m_Renderers", objects(vec![render])),
    ]);
    super::vmdl::build_particle(&[TEXTURE.to_owned()], &definition)
}
