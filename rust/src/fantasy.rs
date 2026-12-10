//! Coherent fantasy-film recipe library, adapted from the Python creative director.
//! A small deterministic subset is selected per topic: variety without mixing incompatible worlds.
use sha2::{Digest,Sha256};

const LOOKS:&[&str]=&[
"grounded live-action medieval fantasy","dark gothic fantasy film","high-fantasy epic with monumental scale",
"photoreal creature-feature fantasy","mysterious enchanted-forest fantasy","mythic ancient-world fantasy",
"snowbound northern fantasy","desert kingdom fantasy","underwater kingdom fantasy",
"sky-island floating-citadel fantasy","ruined empire after the war","court intrigue with restrained magic",
"dark fairytale with practical creature effects","premium photoreal fantasy-game cinematic",
"swashbuckling adventure fantasy","cosmic celestial fantasy"];
const WORLDS:&[&str]=&[
"rain-soaked medieval castle and narrow torchlit corridors","busy medieval market at dawn",
"throne room with tall windows and banners","wind-battered battlements above a stormy sea",
"dragon nesting grounds in a volcanic mountain","ancient forest with enormous roots and low ground fog",
"snow-covered fortress during a blizzard","desert citadel with sandstone arches and blowing dust",
"underground dwarven hall with colossal machinery","ruined temple covered in vines","moonlit lake and half-submerged shrine",
"floating islands connected by rope bridges","royal library with ladders, maps and candlelight",
"medieval village during an evacuation","hidden creature sanctuary","crystal cavern lit by reflected natural light",
"ancient bridge above a ravine","healer's chamber with practical herbs and tools","secret passage behind a tapestry",
"crowded royal banquet interrupted by a creature","ship deck in rough seas","abandoned watchtower at sunrise"];
const SHOTS:&[&str]=&[
"extreme-wide establishing shot","wide tracking shot following a character","medium two-shot showing a relationship",
"over-the-shoulder reveal","low-angle creature reveal emphasizing scale","eye-level dialogue coverage",
"tight facial reaction close-up","close-up of hands performing a specific action","macro insert of a named clue or prop",
"side-profile tracking shot","foreground-obstructed spying shot","slow push-in as the truth lands",
"pull-back revealing a hidden threat","controlled handheld movement during danger","silhouette framed by a doorway",
"rack-focus from clue to character reaction","top-down geography shot only when spatial clarity matters"];
const LIGHT:&[&str]=&[
"warm torchlight against cool moonlight","overcast daylight with realistic soft shadows",
"storm flashes briefly revealing the creature","dawn backlight through mist","candlelight with deep but readable shadows",
"firelight reflecting on wet armor","cold blue snow light with warm windows in the distance",
"dusty late-afternoon sunbeams","subtle bioluminescence limited to the magical subject",
"natural window light in a quiet emotional scene","smoke and ember light after a battle"];
const CREATURES:&[&str]=&[
"ancient dragon with believable weight, scales and wing mechanics","small injured dragon with expressive eyes and physical vulnerability",
"massive guardian golem with stone joints and heavy movement","wolf-like shadow creature with readable anatomy",
"griffin with feathered wings and believable takeoff","phoenix with physical feathers and controlled flame",
"giant serpent moving through real environmental obstacles","armored troll with practical-looking skin and heavy footsteps",
"unicorn behaving like a real animal","spectral knight with worn armor and restrained supernatural effects",
"sea creature emerging from believable water and spray","ancient giant whose scale is shown against architecture"];
const STORY:&[&str]=&[
"secret identity exposed at the worst possible moment","reluctant protector hiding a dangerous secret",
"enemy forced to cooperate to survive","a tiny clue changes the meaning of an earlier scene",
"a promise tested by an impossible choice","a creature feared by everyone protects one child",
"a royal order contradicts what the hero witnessed","a rescue reveals the rescued person was hiding something",
"a harmless object turns out to be the key to the danger","a powerful character loses control of their own magic",
"a betrayal is implied before the final beat","a character chooses mercy and pays an immediate cost",
"a quiet conversation is interrupted by a physical threat","a victory creates a larger problem",
"a familiar location contains a hidden second purpose","the guarded person saves the guard"];
fn pick<'a>(items:&'a [&'a str],seed:&[u8],offset:usize)->&'a str{
 let mut h=Sha256::new();h.update(seed);h.update((offset as u64).to_le_bytes());
 let digest=h.finalize();let n=u64::from_le_bytes(digest[..8].try_into().unwrap_or([0;8])) as usize;
 items[n%items.len()]
}
pub fn production_rules(topic:&str)->String{
 let seed=topic.trim().to_lowercase();
 let look=pick(LOOKS,seed.as_bytes(),0);let world=pick(WORLDS,seed.as_bytes(),1);
 let light=pick(LIGHT,seed.as_bytes(),2);let creature=pick(CREATURES,seed.as_bytes(),3);
 let story=pick(STORY,seed.as_bytes(),4);
 let shots=(0..4).map(|i|pick(SHOTS,seed.as_bytes(),5+i)).collect::<Vec<_>>().join("; ");
 format!("FANTASY FILM RECIPE (keep this episode coherent): dominant look: {look}. primary world: {world}. lighting: {light}. story engine: {story}. Creature design if a creature is present: {creature}. Shot grammar for the episode: {shots}. Keep the same cast identity, clothing, body proportions, props, architecture, weather and lighting logic across adjacent scenes. Hooded characters wear a fitted hooded sweatshirt/jacket with visible torso, sleeves and hands—not a floor-length cloak. Never recolor, mirror, crop or lightly alter one image and pretend it is a new shot. Each shot must show the exact narrated action; no unrelated stock footage. Magic must affect real objects, light, cloth, dust or water and remain physically legible. Choose only details relevant to this script; do not force a creature into a story that has none. Original characters and world only; do not imitate an existing franchise.")
}
#[cfg(test)]mod tests{use super::*;#[test]fn recipe_is_stable_and_topic_sensitive(){assert_eq!(production_rules("the lost dragon"),production_rules("the lost dragon"));assert_ne!(production_rules("the lost dragon"),production_rules("a haunted library"));}#[test]fn recipe_contains_continuity_rules(){assert!(production_rules("castle mystery").contains("fitted hooded sweatshirt"));}}
