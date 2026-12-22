//! Exécution isolée des composants WebAssembly.
//!
//! Le contrat est décrit dans `wit/emotion.wit`. L'interface dynamique de
//! wasmtime est utilisée à la place de `bindgen!`, qui génère du code `unsafe`.

use heart_core::{Context, DeltaRule};
use wasmtime::component::types::{ComponentItem, Type};
use wasmtime::component::{Component, InstancePre, Linker, Val};
use wasmtime::{Config, Engine, Store, StoreLimits, StoreLimitsBuilder, Trap};

const FUEL_PER_CALL: u64 = 10_000_000;
const MEMORY_LIMIT_BYTES: usize = 16 * 1024 * 1024;
const MAX_MESSAGE_CHARS: usize = 200;

const EXPORT: &str = "evaluate";
/// Signature attendue de `evaluate`, telle que l'écrit [`describe`].
const SIGNATURE: &str = "{appraisal:{goal:f64,novelty:f64,threat:f64,fairness:f64,\
self-gain:f64,other-gain:f64},personality:{openness:f64,conscientiousness:f64,\
extraversion:f64,agreeableness:f64,neuroticism:f64},intensity:f64,baseline:f64}\
->result<f64,string>";

pub(crate) struct WasmHost {
    engine: Engine,
}

impl WasmHost {
    pub fn new() -> Result<Self, String> {
        let mut config = Config::new();
        config
            .wasm_component_model(true)
            .consume_fuel(true)
            // Sans ces deux réglages, le fuel consommé et les bits d'un NaN
            // pourraient varier d'une plateforme à l'autre.
            .memory_init_cow(false)
            .cranelift_nan_canonicalization(true)
            .wasm_relaxed_simd(false);
        let engine = Engine::new(&config).map_err(|error| error.to_string())?;
        Ok(Self { engine })
    }

    /// Compile un composant et vérifie qu'il respecte le contrat.
    pub fn load(&self, bytes: &[u8]) -> Result<WasmRule, String> {
        let component = Component::from_binary(&self.engine, bytes)
            .map_err(|error| shorten(&format!("composant invalide : {error:#}")))?;
        self.check_imports(&component)?;
        self.check_export(&component)?;
        let pre = Linker::new(&self.engine)
            .instantiate_pre(&component)
            .map_err(|error| shorten(&format!("composant inutilisable : {error:#}")))?;
        let rule = WasmRule { pre };
        // Un composant qui échoue dès son démarrage ne marchera jamais.
        rule.instantiate()?;
        Ok(rule)
    }

    /// Le `use types` du contrat produit un import qui ne contient que des
    /// types. Tout import capable d'agir est refusé.
    fn check_imports(&self, component: &Component) -> Result<(), String> {
        let ty = component.component_type();
        for (name, import) in ty.imports(&self.engine) {
            let only_types = match &import.ty {
                ComponentItem::Type(_) => true,
                ComponentItem::ComponentInstance(instance) => instance
                    .exports(&self.engine)
                    .all(|(_, item)| matches!(item.ty, ComponentItem::Type(_))),
                _ => false,
            };
            if !only_types {
                return Err(shorten(&format!("import interdit : {name}")));
            }
        }
        Ok(())
    }

    fn check_export(&self, component: &Component) -> Result<(), String> {
        let ty = component.component_type();
        let found = ty
            .exports(&self.engine)
            .find_map(|(name, export)| match export.ty {
                ComponentItem::ComponentFunc(func) if name == EXPORT => Some(func),
                _ => None,
            })
            .ok_or_else(|| format!("le composant n'exporte pas la fonction {EXPORT}"))?;
        let params: Vec<_> = found.params().map(|(_, ty)| describe(&ty)).collect();
        let results: Vec<_> = found.results().map(|ty| describe(&ty)).collect();
        if format!("{}->{}", params.join(","), results.join(",")) != SIGNATURE {
            return Err(format!(
                "la signature de {EXPORT} ne suit pas wit/emotion.wit"
            ));
        }
        Ok(())
    }
}

/// Écrit un type du contrat sous forme de texte, pour le comparer.
fn describe(ty: &Type) -> String {
    let side = |ty: Option<Type>| ty.map_or_else(|| "_".into(), |ty| describe(&ty));
    match ty {
        Type::Float64 => "f64".into(),
        Type::String => "string".into(),
        Type::Record(record) => {
            let fields: Vec<_> = record
                .fields()
                .map(|field| format!("{}:{}", field.name, describe(&field.ty)))
                .collect();
            format!("{{{}}}", fields.join(","))
        }
        Type::Result(result) => format!("result<{},{}>", side(result.ok()), side(result.err())),
        _ => "autre".into(),
    }
}

pub(crate) struct WasmRule {
    pre: InstancePre<StoreLimits>,
}

impl WasmRule {
    /// Instance neuve, avec sa propre réserve de fuel et de mémoire.
    fn instantiate(&self) -> Result<(Store<StoreLimits>, wasmtime::component::Instance), String> {
        let limits = StoreLimitsBuilder::new()
            .memory_size(MEMORY_LIMIT_BYTES)
            // La limite de taille vaut par mémoire : une seule est permise.
            .memories(1)
            .table_elements(100_000)
            .build();
        let mut store = Store::new(self.pre.engine(), limits);
        store.limiter(|limits| limits);
        store.set_fuel(FUEL_PER_CALL).map_err(failure)?;
        let instance = self.pre.instantiate(&mut store).map_err(failure)?;
        Ok((store, instance))
    }
}

impl DeltaRule for WasmRule {
    fn delta(&self, context: &Context) -> Result<f64, String> {
        let (mut store, instance) = self.instantiate()?;
        let evaluate = instance
            .get_func(&mut store, EXPORT)
            .ok_or_else(|| format!("fonction {EXPORT} absente"))?;
        let mut results = [Val::Bool(false)];
        evaluate
            .call(&mut store, &[context_value(context)], &mut results)
            .map_err(failure)?;
        match results {
            [Val::Result(Ok(Some(value)))] => match *value {
                Val::Float64(delta) => Ok(delta),
                _ => Err("résultat inattendu".into()),
            },
            [Val::Result(Err(Some(value)))] => match *value {
                Val::String(message) => Err(shorten(&format!("erreur du composant : {message}"))),
                _ => Err("résultat inattendu".into()),
            },
            _ => Err("résultat inattendu".into()),
        }
    }
}

fn context_value(context: &Context) -> Val {
    let Context {
        appraisal: a,
        personality: p,
        intensity,
        baseline,
    } = context;
    record([
        (
            "appraisal",
            record([
                ("goal", Val::Float64(a.goal)),
                ("novelty", Val::Float64(a.novelty)),
                ("threat", Val::Float64(a.threat)),
                ("fairness", Val::Float64(a.fairness)),
                ("self-gain", Val::Float64(a.self_gain)),
                ("other-gain", Val::Float64(a.other_gain)),
            ]),
        ),
        (
            "personality",
            record([
                ("openness", Val::Float64(p.openness)),
                ("conscientiousness", Val::Float64(p.conscientiousness)),
                ("extraversion", Val::Float64(p.extraversion)),
                ("agreeableness", Val::Float64(p.agreeableness)),
                ("neuroticism", Val::Float64(p.neuroticism)),
            ]),
        ),
        ("intensity", Val::Float64(*intensity)),
        ("baseline", Val::Float64(*baseline)),
    ])
}

fn record<const N: usize>(fields: [(&str, Val); N]) -> Val {
    Val::Record(fields.map(|(name, value)| (name.to_owned(), value)).into())
}

fn failure(error: wasmtime::Error) -> String {
    match error.downcast_ref::<Trap>() {
        Some(Trap::OutOfFuel) => "limite de calcul dépassée".into(),
        Some(trap) => format!("arrêt du composant : {trap}"),
        None => shorten(&format!("échec du composant : {error:#}")),
    }
}

/// Un message peut venir du composant : sa longueur est bornée.
fn shorten(message: &str) -> String {
    message.chars().take(MAX_MESSAGE_CHARS).collect()
}
