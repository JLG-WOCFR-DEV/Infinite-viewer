//! The two uses S0 can score without human judgements: finding the variants of a photo, and grouping series.
//!
//! Every parameter is chosen on the calibration half; every published figure comes from the test half.

use std::collections::{BTreeMap, HashMap};

use serde_json::{Value, json};

use crate::cluster::{Pair, single_linkage};
use crate::corpus::{Photo, Role};
use crate::features::{Features, hash_distance, histogram_distance, print_distance, through_int8};
use crate::metrics::{b_cubed, bootstrap, f1, recall_at};

/// Resamples behind each 95 % interval.
const ROUNDS: usize = 2000;
const SEED: u64 = 20_261_229;
/// The gate of jalon S: a candidate must beat the best classical reference by this much.
pub const REQUIRED_GAIN: f64 = 0.05;
/// The gate of jalon S: what one byte per value may cost in Recall@10, and how large a stored vector may be.
const INT8_LOSS_MAX: f64 = 0.01;
const VECTOR_BYTES_MAX: usize = 1024;
/// Weights of the hash against the histogram that calibration may choose.
const WEIGHTS: [f32; 5] = [0.0, 0.25, 0.5, 0.75, 1.0];
const SECONDS: [f64; 10] = [2.0, 3.0, 5.0, 8.0, 10.0, 15.0, 20.0, 30.0, 45.0, 60.0];

/// A generated variant of the photo at index `source`.
#[derive(Debug, Clone)]
pub struct Variant {
    pub source: usize,
    pub kind: &'static str,
    pub features: Features,
}

/// The corpus, its features and its halves.
#[derive(Debug, Clone, Copy)]
pub struct Data<'a> {
    pub photos: &'a [Photo],
    pub features: &'a [Features],
    pub variants: &'a [Variant],
    /// Whether each photo is in the test half.
    pub test: &'a [bool],
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Distance {
    /// pHash and histogram; the field is the weight of the hash.
    Classical(f32),
    Print,
}

impl Distance {
    fn between(self, a: &Features, b: &Features) -> f32 {
        match self {
            Self::Classical(weight) => {
                weight.mul_add(hash_distance(a, b), (1.0 - weight) * histogram_distance(a, b))
            }
            Self::Print => print_distance(a, b),
        }
    }
}

fn mean(values: &[f64]) -> f64 {
    #[allow(clippy::cast_precision_loss, reason = "counts of a small corpus")]
    let count = values.len() as f64;
    if values.is_empty() {
        0.0
    } else {
        values.iter().sum::<f64>() / count
    }
}

fn round(value: f64) -> f64 {
    (value * 10_000.0).round() / 10_000.0
}

// ---- variants --------------------------------------------------------------------------------------------------

/// Mean recall of one scene, whose photos were each searched in the whole half.
#[derive(Debug, Clone, Copy)]
struct Scene {
    role: Role,
    recall: f64,
}

fn scenes(data: Data<'_>, test: bool, distance: Distance, k: usize) -> Vec<Scene> {
    let gallery: Vec<usize> = (0..data.photos.len()).filter(|i| data.test[*i] == test).collect();
    let mut groups: BTreeMap<(Role, &str), Vec<f64>> = BTreeMap::new();
    for &query in &gallery {
        let photo = &data.photos[query];
        if !matches!(photo.role, Role::Light | Role::Angle) {
            continue;
        }
        let ranked = gallery
            .iter()
            .filter(|other| **other != query)
            .map(|&other| {
                (
                    distance.between(&data.features[query], &data.features[other]),
                    data.photos[other].group == photo.group,
                )
            })
            .collect();
        if let Some(recall) = recall_at(k, ranked) {
            groups.entry((photo.role, &photo.group)).or_default().push(recall);
        }
    }
    groups
        .into_iter()
        .map(|((role, _), recalls)| Scene {
            role,
            recall: mean(&recalls),
        })
        .collect()
}

/// The score of the gate: light and angle count as much as each other, whatever their number of scenes.
fn balanced<'a>(scenes: impl Iterator<Item = &'a Scene>) -> f64 {
    let (light, angle): (Vec<&Scene>, Vec<&Scene>) = scenes.partition(|scene| scene.role == Role::Light);
    let score = |scenes: Vec<&Scene>| mean(&scenes.iter().map(|scene| scene.recall).collect::<Vec<_>>());
    f64::midpoint(score(light), score(angle))
}

fn generated(data: Data<'_>, distance: Distance, k: usize) -> Value {
    let gallery: Vec<usize> = (0..data.photos.len()).filter(|i| data.test[*i]).collect();
    let mut kinds: BTreeMap<&str, Vec<f64>> = BTreeMap::new();
    for variant in data.variants.iter().filter(|variant| data.test[variant.source]) {
        let ranked = gallery
            .iter()
            .map(|&other| {
                (
                    distance.between(&variant.features, &data.features[other]),
                    other == variant.source,
                )
            })
            .collect();
        if let Some(recall) = recall_at(k, ranked) {
            kinds.entry(variant.kind).or_default().push(recall);
        }
    }
    kinds
        .into_iter()
        .map(|(kind, recalls)| {
            (
                kind.to_owned(),
                json!({ "queries": recalls.len(), "recall": round(mean(&recalls)) }),
            )
        })
        .collect::<serde_json::Map<_, _>>()
        .into()
}

fn near_variants(data: Data<'_>) -> Value {
    let calibrated = WEIGHTS
        .into_iter()
        .map(|weight| {
            (
                weight,
                balanced(scenes(data, false, Distance::Classical(weight), 10).iter()),
            )
        })
        .fold((0.0f32, f64::NEG_INFINITY), |best, next| {
            if next.1 > best.1 { next } else { best }
        });
    let classical = Distance::Classical(calibrated.0);
    let methods = [("phash+histogram", classical), ("vision", Distance::Print)];
    let results: Vec<Vec<Scene>> = methods.iter().map(|(_, d)| scenes(data, true, *d, 10)).collect();
    let rows: Vec<Value> = methods
        .iter()
        .zip(&results)
        .map(|((name, distance), scenes_at_10)| {
            let family = |role| {
                let of: Vec<f64> = scenes_at_10
                    .iter()
                    .filter(|s| s.role == role)
                    .map(|s| s.recall)
                    .collect();
                json!({ "scenes": of.len(), "recallAt10": round(mean(&of)) })
            };
            json!({
                "method": name,
                "parameters": match distance {
                    Distance::Classical(weight) => json!({ "hashWeight": weight }),
                    Distance::Print => json!({}),
                },
                "recallAt10": round(balanced(scenes_at_10.iter())),
                "recallAt1": round(balanced(scenes(data, true, *distance, 1).iter())),
                "light": family(Role::Light),
                "angle": family(Role::Angle),
                "generatedRecallAt10": generated(data, *distance, 10),
                "generatedRecallAt1": generated(data, *distance, 1),
            })
        })
        .collect();
    let gain = |sample: &[usize]| {
        balanced(sample.iter().map(|i| &results[1][*i])) - balanced(sample.iter().map(|i| &results[0][*i]))
    };
    let all: Vec<usize> = (0..results[0].len()).collect();
    json!({
        "measure": "Recall@10, mean of the light and angle families, each the mean of its scenes",
        "galleryPhotos": data.test.iter().filter(|test| **test).count(),
        "methods": rows,
        "visionInt8": int8(data, balanced(results[1].iter())),
        "visionAgainstClassical": verdict("phash+histogram", gain(&all), bootstrap(all.len(), ROUNDS, SEED, gain)),
    })
}

/// The cost of storing the prints as one signed byte per value and a scale.
fn int8(data: Data<'_>, recall: f64) -> Value {
    let features: Vec<Features> = data
        .features
        .iter()
        .map(|features| Features {
            print: features.print.as_deref().map(through_int8),
            ..features.clone()
        })
        .collect();
    let stored = balanced(
        scenes(
            Data {
                features: &features,
                ..data
            },
            true,
            Distance::Print,
            10,
        )
        .iter(),
    );
    let bytes = features
        .iter()
        .find_map(|features| features.print.as_ref())
        .map_or(0, |print| print.len() + 4);
    json!({
        "recallAt10": round(stored),
        "loss": round(recall - stored),
        "lossMax": INT8_LOSS_MAX,
        "vectorBytes": bytes,
        "vectorBytesMax": VECTOR_BYTES_MAX,
        "passes": recall - stored <= INT8_LOSS_MAX && (1..=VECTOR_BYTES_MAX).contains(&bytes),
    })
}

fn verdict(reference: &str, gain: f64, (low, high): (f64, f64)) -> Value {
    json!({
        "reference": reference,
        "gain": round(gain),
        "ci95": [round(low), round(high)],
        "requiredGain": REQUIRED_GAIN,
        "passes": gain >= REQUIRED_GAIN && low > 0.0,
    })
}

// ---- series ----------------------------------------------------------------------------------------------------

/// A method, its calibration score and the precision and recall of each test photo.
type Scored = (&'static str, f64, Vec<(f64, f64)>);

/// One grouping rule with its parameters.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Rule {
    Time { seconds: f64 },
    TimeHash { seconds: f64, bits: f32 },
    Classical { weight: f32, limit: f32 },
    Print { limit: f32 },
    TimeClassical { seconds: f64, weight: f32, limit: f32 },
    TimePrint { seconds: f64, limit: f32 },
}

impl Rule {
    fn accepts(self, pair: &Pair) -> bool {
        match self {
            Self::Time { seconds } => pair.seconds <= seconds,
            Self::TimeHash { seconds, bits } => pair.seconds <= seconds && pair.hash * 64.0 <= bits,
            Self::Classical { weight, limit } => {
                weight.mul_add(pair.hash, (1.0 - weight) * pair.histogram) <= limit
            }
            Self::TimeClassical {
                seconds,
                weight,
                limit,
            } => pair.seconds <= seconds && Self::Classical { weight, limit }.accepts(pair),
            Self::Print { limit } => pair.print <= limit,
            Self::TimePrint { seconds, limit } => pair.seconds <= seconds && pair.print <= limit,
        }
    }

    fn parameters(self) -> Value {
        match self {
            Self::Time { seconds } => json!({ "seconds": seconds }),
            Self::TimeHash { seconds, bits } => json!({ "seconds": seconds, "hashBits": bits }),
            Self::Classical { weight, limit } => json!({ "hashWeight": weight, "limit": limit }),
            Self::TimeClassical {
                seconds,
                weight,
                limit,
            } => {
                json!({ "seconds": seconds, "hashWeight": weight, "limit": limit })
            }
            Self::Print { limit } => json!({ "limit": limit }),
            Self::TimePrint { seconds, limit } => json!({ "seconds": seconds, "limit": limit }),
        }
    }
}

/// The phone photos of one half, their true groups and the pairs a rule may join.
struct Half {
    pairs: Vec<Pair>,
    truth: Vec<usize>,
    series: Vec<bool>,
    /// Photos taken in one go, resampled together: no gap above a minute within a camera.
    runs: Vec<Vec<usize>>,
}

#[allow(
    clippy::cast_precision_loss,
    reason = "milliseconds between two photos of a few years"
)]
fn half(data: Data<'_>, test: bool) -> Half {
    let mut members: Vec<usize> = (0..data.photos.len())
        .filter(|i| data.test[*i] == test && matches!(data.photos[*i].role, Role::Series | Role::Isolated))
        .collect();
    members.sort_by_key(|i| (&data.photos[*i].unit, data.photos[*i].captured_at_ms));
    let seconds = |a: usize, b: usize| match (data.photos[a].captured_at_ms, data.photos[b].captured_at_ms) {
        (Some(a), Some(b)) => (a - b).abs() as f64 / 1000.0,
        _ => f64::INFINITY,
    };
    let mut names: HashMap<&str, usize> = HashMap::new();
    let mut out = Half {
        pairs: Vec::new(),
        truth: Vec::new(),
        series: Vec::new(),
        runs: Vec::new(),
    };
    for (index, &photo) in members.iter().enumerate() {
        let next = names.len();
        out.truth
            .push(*names.entry(&data.photos[photo].group).or_insert(next));
        out.series.push(data.photos[photo].role == Role::Series);
        let same_camera = |other: usize| data.photos[other].unit == data.photos[photo].unit;
        let continues =
            index > 0 && same_camera(members[index - 1]) && seconds(members[index - 1], photo) <= 60.0;
        match out.runs.last_mut() {
            Some(run) if continues => run.push(index),
            _ => out.runs.push(vec![index]),
        }
        for (earlier, &other) in members
            .iter()
            .enumerate()
            .take(index)
            .filter(|(_, other)| same_camera(**other))
        {
            let (a, b) = (&data.features[other], &data.features[photo]);
            out.pairs.push(Pair {
                a: earlier,
                b: index,
                seconds: seconds(other, photo),
                hash: hash_distance(a, b),
                histogram: histogram_distance(a, b),
                print: print_distance(a, b),
            });
        }
    }
    // The gate reads series only: a photo alone for ten minutes is no test of a rule that knows the time.
    out.runs.retain(|run| run.iter().any(|index| out.series[*index]));
    out
}

impl Half {
    fn items(&self, rule: Rule) -> Vec<(f64, f64)> {
        b_cubed(
            &single_linkage(self.truth.len(), &self.pairs, |pair| rule.accepts(pair)),
            &self.truth,
        )
    }

    fn series_f1(&self, items: &[(f64, f64)]) -> f64 {
        f1(items
            .iter()
            .zip(&self.series)
            .filter(|(_, series)| **series)
            .map(|(item, _)| *item))
    }
}

/// `count` limits spread over the distances of photos taken within a minute of each other.
fn limits(pairs: &[Pair], count: usize, of: impl Fn(&Pair) -> f32) -> Vec<f32> {
    let mut near: Vec<f32> = pairs.iter().filter(|pair| pair.seconds <= 60.0).map(of).collect();
    near.sort_by(f32::total_cmp);
    (0..=count)
        .filter_map(|i| near.get(near.len().saturating_sub(1) * i / count).copied())
        .collect()
}

fn families(pairs: &[Pair]) -> [(&'static str, bool, Vec<Rule>); 6] {
    let bits: Vec<f32> = (0u8..=32).step_by(2).map(f32::from).collect();
    let prints = limits(pairs, 60, |pair| pair.print);
    let classical: Vec<(f32, f32)> = WEIGHTS
        .into_iter()
        .flat_map(|weight| {
            limits(pairs, 60, |pair| {
                weight.mul_add(pair.hash, (1.0 - weight) * pair.histogram)
            })
            .into_iter()
            .map(move |limit| (weight, limit))
        })
        .collect();
    let timed = |make: &dyn Fn(f64) -> Vec<Rule>| SECONDS.into_iter().flat_map(make).collect::<Vec<_>>();
    [
        ("time", false, timed(&|seconds| vec![Rule::Time { seconds }])),
        (
            "time+phash",
            false,
            timed(&|seconds| {
                bits.iter()
                    .map(|&bits| Rule::TimeHash { seconds, bits })
                    .collect()
            }),
        ),
        (
            "phash+histogram",
            false,
            classical
                .iter()
                .map(|&(weight, limit)| Rule::Classical { weight, limit })
                .collect(),
        ),
        (
            "time+phash+histogram",
            false,
            timed(&|seconds| {
                classical
                    .iter()
                    .map(|&(weight, limit)| Rule::TimeClassical {
                        seconds,
                        weight,
                        limit,
                    })
                    .collect()
            }),
        ),
        (
            "vision",
            true,
            prints.iter().map(|&limit| Rule::Print { limit }).collect(),
        ),
        (
            "time+vision",
            true,
            timed(&|seconds| {
                prints
                    .iter()
                    .map(|&limit| Rule::TimePrint { seconds, limit })
                    .collect()
            }),
        ),
    ]
}

fn series(data: Data<'_>) -> Value {
    let (calibration, test) = (half(data, false), half(data, true));
    let mut rows = Vec::new();
    let mut scored: Vec<(bool, Scored)> = Vec::new();
    for (name, candidate, rules) in families(&calibration.pairs) {
        let chosen = rules
            .into_iter()
            .map(|rule| (rule, calibration.series_f1(&calibration.items(rule))))
            .reduce(|best, next| if next.1 > best.1 { next } else { best });
        let Some((rule, score)) = chosen else { continue };
        let items = test.items(rule);
        rows.push(json!({
            "method": name,
            "kind": if candidate { "vision" } else { "classical" },
            "parameters": rule.parameters(),
            "calibrationF1": round(score),
            "f1": round(test.series_f1(&items)),
            "f1WithIsolatedPhotos": round(f1(items.iter().copied())),
        }));
        scored.push((candidate, (name, score, items)));
    }
    // The strongest of each kind is chosen on calibration, never on the figure it is judged by.
    let strongest = |kind: bool| {
        scored
            .iter()
            .filter(|(candidate, _)| *candidate == kind)
            .map(|(_, scored)| scored)
            .reduce(|best, next| if next.1 > best.1 { next } else { best })
    };
    let against = |reference: Option<&Scored>| {
        let (Some((reference, _, classical)), Some((candidate, _, vision))) = (reference, strongest(true))
        else {
            return Value::Null;
        };
        let over = |items: &[(f64, f64)], sample: &[usize]| {
            f1(sample
                .iter()
                .flat_map(|run| &test.runs[*run])
                .map(|index| items[*index]))
        };
        let gain = |sample: &[usize]| over(vision, sample) - over(classical, sample);
        let all: Vec<usize> = (0..test.runs.len()).collect();
        let mut value = verdict(reference, gain(&all), bootstrap(all.len(), ROUNDS, SEED, gain));
        value["candidate"] = json!(candidate);
        value
    };
    let time_hash = scored
        .iter()
        .map(|(_, scored)| scored)
        .find(|scored| scored.0 == "time+phash");
    let size = |half: &Half| {
        json!({
            "photos": half.truth.len(),
            "seriesPhotos": half.series.iter().filter(|series| **series).count(),
            "runs": half.runs.len(),
        })
    };
    json!({
        "measure": "B-cubed F1 over the photos of series; isolated photos are in the clustering as distractors",
        "calibration": size(&calibration),
        "test": size(&test),
        "methods": rows,
        "visionAgainstTimeHash": against(time_hash),
        "visionAgainstStrongestClassical": against(strongest(false)),
    })
}

/// Every quality figure of the bench. The same input gives the same value.
#[must_use]
pub fn quality(data: Data<'_>) -> Value {
    json!({
        "bootstrapRounds": ROUNDS,
        "nearVariants": near_variants(data),
        "series": series(data),
        "visualSimilarity": "not measured: it needs human judgements, collected once with the S1 candidates",
    })
}
