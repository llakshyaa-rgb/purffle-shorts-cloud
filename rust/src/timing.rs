//! Fast, allocation-conscious narration timing and caption layout primitives.
use serde::{Deserialize, Serialize};

/// Languages whose writing systems do not separate words with spaces.
pub const NO_SPACE_LANGS: &[&str] = &["zh", "ja", "th", "lo", "km", "my"];
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Word { pub text: String, pub start: f64, pub end: f64, pub speaker: String }
impl Word {
    pub fn new(text: impl Into<String>, start: f64, end: f64) -> Self {
        Self { text: text.into(), start, end, speaker: "A".into() }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct SceneTiming { pub index: usize, pub start: f64, pub end: f64, pub part: usize }
impl SceneTiming { pub fn duration(&self) -> f64 { self.end - self.start } }
#[derive(Clone, Debug, PartialEq)]
pub struct CaptionChunk { pub words: Vec<Word>, pub start: f64, pub end: f64 }
impl CaptionChunk {
    pub fn text(&self) -> String { self.words.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ") }
    pub fn speaker(&self) -> &str { self.words.first().map(|w| w.speaker.as_str()).unwrap_or("A") }
}

fn is_cjk_lang(lang: &str) -> bool {
    matches!(lang.split('-').next().unwrap_or(lang), "zh" | "ja")
}

pub fn tokenize(text: &str, language: &str) -> Vec<String> {
    if !is_cjk_lang(language) {
        return text.split_whitespace().map(str::to_owned).collect();
    }
    let mut out = Vec::new();
    let mut part = String::new();
    for ch in text.chars() {
        if "，。！？、；：,.!?;: \t\n\r".contains(ch) {
            if !part.is_empty() { split_cjk_part(&mut out, &part); part.clear(); }
            if !ch.is_whitespace() {
                if let Some(last) = out.last_mut() { last.push(ch); }
            }
        } else { part.push(ch); }
    }
    if !part.is_empty() { split_cjk_part(&mut out, &part); }
    out
}
fn split_cjk_part(out: &mut Vec<String>, part: &str) {
    let chars: Vec<char> = part.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let end = (i + 4).min(chars.len());
        out.push(chars[i..end].iter().collect());
        i = end;
    }
}
fn norm_len(token: &str) -> usize {
    token.chars().filter(|c| c.is_ascii_alphanumeric()).count()
}
fn weight(token: &str) -> f64 {
    let mut w = norm_len(token) as f64 + 2.0;
    match token.chars().last().unwrap_or(' ') {
        '.' | '!' | '?' | '。' | '！' | '？' => w += 4.0,
        ',' | ';' | ':' | '，' | '；' | '：' | '、' => w += 2.0,
        _ => {}
    }
    w
}
fn punctuation_pause(token: &str) -> (f64, f64) {
    match token.chars().last().unwrap_or(' ') {
        '.' | '!' | '?' | '。' | '！' | '？' => (4.0, 0.4),
        ',' | ';' | ':' | '，' | '；' | '：' | '、' => (2.0, 0.3),
        _ => (0.0, 0.0),
    }
}
pub fn estimate_timings(tokens: &[String], duration: f64, lead: f64, tail: f64) -> Vec<Word> {
    if tokens.is_empty() { return Vec::new(); }
    let weights: Vec<f64> = tokens.iter().map(|t| weight(t)).collect();
    let sum: f64 = weights.iter().sum();
    let scale = (duration - lead - tail).max(0.1) / sum.max(f64::EPSILON);
    let mut t = lead;
    tokens.iter().zip(weights).map(|(token, w)| {
        let d = w * scale;
        let (pause_weight, pause_fraction) = punctuation_pause(token);
        let pause = if pause_weight == 0.0 { 0.0 } else { (pause_weight * scale).min(d * pause_fraction) };
        let word = Word::new(token.clone(), round3(t), round3(t + d - pause));
        t += d;
        word
    }).collect()
}
fn round3(v:f64)->f64{
 if !v.is_finite(){return v;}
 let scaled=v*1000.0;let floor=scaled.floor();let fraction=scaled-floor;
 let rounded=if fraction<0.5{floor}else if fraction>0.5{floor+1.0}else if (floor as i64)%2==0{floor}else{floor+1.0};
 rounded/1000.0
}

const SENTENCE_MARKS:&str=".!?。！？";
const CLAUSE_MARKS:&str=",;:，；：、";
fn anchor_phrases(tokens:&[String],weights:&[f64],lo:usize,hi:usize,t0:f64,t1:f64,silences:&[(f64,f64)],marks:&str)->Vec<(usize,f64,f64)>{
 let mut cuts=Vec::new();let mut segment_token=lo;let mut segment_time=t0;
 if hi<=lo{return cuts;}
 for i in lo..hi.saturating_sub(1){
  if !tokens[i].chars().last().is_some_and(|c|marks.contains(c)){continue;}
  let rest=weights[segment_token..hi].iter().sum::<f64>();
  if rest<=f64::EPSILON{continue;}
  let prefix=weights[segment_token..=i].iter().sum::<f64>();
  let predicted=segment_time+(t1-segment_time)*prefix/rest;
  let window=0.35*(predicted-segment_time)+0.2;
  let near=silences.iter().filter(|(a,b)|{
   let middle=(a+b)/2.0;segment_time<middle&&middle<t1&&(middle-predicted).abs()<=window
  }).min_by(|a,b|{
   let score=|p:&(f64,f64)|( ((p.0+p.1)/2.0-predicted).abs()-0.5*(p.1-p.0) );
   score(a).total_cmp(&score(b))
  });
  if let Some((a,b))=near{
   cuts.push((i,*a,*b));segment_token=i+1;segment_time=*b;
  }
 }
 cuts
}
/// Pin sentence and clause ends to detected audio silences; estimate only between real pauses.
fn normalized_alignment_token(value:&str)->String{
 value.to_ascii_lowercase().chars().filter(|ch|ch.is_ascii_alphanumeric()).collect()
}
fn longest_matching_block(a:&[String],b:&[String],alo:usize,ahi:usize,blo:usize,bhi:usize)->(usize,usize,usize){
 let mut previous=vec![0usize;bhi.saturating_sub(blo)];let mut best=(alo,blo,0usize);
 for i in alo..ahi{
  let mut current=vec![0usize;previous.len()];
  for j in blo..bhi{
   let offset=j-blo;
   if a[i]==b[j]{
    let size=if offset>0{previous[offset-1]+1}else{1};
    current[offset]=size;
    if size>best.2{best=(i+1-size,j+1-size,size);}
   }
  }
  previous=current;
 }
 best
}
/// Transfer an aligner's timestamps onto the exact script tokens and punctuation.
pub fn transfer_timings(tokens:&[String],timed:&[Word],duration:f64)->Vec<Word>{
 if tokens.is_empty(){return Vec::new();}
 if timed.is_empty(){return estimate_timings(tokens,duration,0.05,0.15);}
 let a=tokens.iter().map(|token|normalized_alignment_token(token)).collect::<Vec<_>>();
 let b=timed.iter().map(|word|normalized_alignment_token(&word.text)).collect::<Vec<_>>();
 let mut pending=vec![(0usize,a.len(),0usize,b.len())];let mut blocks=Vec::new();
 while let Some((alo,ahi,blo,bhi))=pending.pop(){
  let (i,j,size)=longest_matching_block(&a,&b,alo,ahi,blo,bhi);
  if size==0{continue;}
  blocks.push((i,j,size));
  if alo<i&&blo<j{pending.push((alo,i,blo,j));}
  if i+size<ahi&&j+size<bhi{pending.push((i+size,ahi,j+size,bhi));}
 }
 blocks.sort_by_key(|block|block.0);
 let mut starts=vec![None::<f64>;tokens.len()];let mut ends=vec![None::<f64>;tokens.len()];
 let mut speakers=vec![None::<String>;tokens.len()];
 for (i,j,size) in blocks{
  for offset in 0..size{
   let source=&timed[j+offset];starts[i+offset]=Some(source.start);ends[i+offset]=Some(source.end);
   speakers[i+offset]=Some(source.speaker.clone());
  }
 }
 let mut index=0usize;
 while index<tokens.len(){
  if starts[index].is_some(){index+=1;continue;}
  let begin=index;while index<tokens.len()&&starts[index].is_none(){index+=1;}
  let left=if begin>0{ends[begin-1].unwrap_or(0.0)}else{0.0};
  let right=if index<tokens.len(){starts[index].unwrap_or(left)}else{(duration-0.1).max(left)};
  let right=right.max(left+0.05*(index-begin) as f64);
  let estimated=estimate_timings(&tokens[begin..index],right-left,0.0,0.0);
  let speaker=if begin>0{speakers[begin-1].clone().unwrap_or_else(||"A".into())}else if index<tokens.len(){speakers[index].clone().unwrap_or_else(||"A".into())}else{"A".into()};
  for (offset,word) in estimated.into_iter().enumerate(){
   starts[begin+offset]=Some(left+word.start);ends[begin+offset]=Some(left+word.end);speakers[begin+offset]=Some(speaker.clone());
  }
 }
 let mut out=Vec::with_capacity(tokens.len());let mut previous=0.0f64;
 for (index,token) in tokens.iter().enumerate(){
  let start=starts[index].unwrap_or(previous).max(previous);
  let end=ends[index].unwrap_or(start+0.04).max(start+0.04);
  out.push(Word{text:token.clone(),start:round3(start),end:round3(end),speaker:speakers[index].clone().unwrap_or_else(||"A".into())});
  previous=start;
 }
 out
}
pub fn anchored_timings(tokens:&[String],duration:f64,silences:&[(f64,f64)])->(Vec<Word>,usize){
 if tokens.is_empty(){return (Vec::new(),0);}
 let mut silences=silences.to_vec();silences.sort_by(|a,b|a.0.total_cmp(&b.0));
 let lead=if silences.first().is_some_and(|s|s.0<=0.05){silences[0].1}else{0.05};
 let end=if silences.last().is_some_and(|s|s.1>=duration-0.05){silences.last().unwrap().0}else{(duration-0.15).max(lead+0.1)};
 let inner=silences.iter().copied().filter(|(a,b)|*a>lead+0.02&&*b<end-0.02).collect::<Vec<_>>();
 let weights=tokens.iter().map(|t|weight(t)).collect::<Vec<_>>();
 let mut cuts=anchor_phrases(tokens,&weights,0,tokens.len(),lead,end,&inner,SENTENCE_MARKS);
 let mut bounds=Vec::<(isize,f64,f64)>::new();bounds.push((-1,lead,lead));
 for (i,a,b) in &cuts{bounds.push((*i as isize,*a,*b));}
 bounds.push((tokens.len() as isize-1,end,end));
 let mut finer=Vec::new();
 for pair in bounds.windows(2){
  let lo=(pair[0].0+1).max(0) as usize;let hi=(pair[1].0+1).max(0) as usize;
  finer.extend(anchor_phrases(tokens,&weights,lo,hi,pair[0].2,pair[1].1,&inner,CLAUSE_MARKS));
 }
 cuts.extend(finer);cuts.sort_by_key(|cut|cut.0);
 bounds.clear();bounds.push((-1,lead,lead));
 for (i,a,b) in &cuts{bounds.push((*i as isize,*a,*b));}
 bounds.push((tokens.len() as isize-1,end,end));
 let mut words=Vec::new();
 for pair in bounds.windows(2){
  let lo=(pair[0].0+1).max(0) as usize;let hi=(pair[1].0+1).max(0) as usize;
  if hi<=lo{continue;}
  let part=&tokens[lo..hi];
  let mut bare=part.to_vec();
  if let Some(last)=bare.last_mut(){
   let trimmed=last.trim_end_matches(|ch:char|SENTENCE_MARKS.contains(ch)||CLAUSE_MARKS.contains(ch));
   if !trimmed.is_empty(){*last=trimmed.to_owned();}
  }
  let estimated=estimate_timings(&bare,(pair[1].1-pair[0].2).max(0.05),0.0,0.0);
  for (token,mut word) in part.iter().zip(estimated){
   word.text=token.clone();word.start=round3(pair[0].2+word.start);word.end=round3(pair[0].2+word.end);
   words.push(word);
  }
  if let Some(last)=words.last_mut(){last.end=round3(pair[1].1);}
 }
 (words,cuts.len())
}
pub fn scene_timeline(scene_texts: &[String], words: &[Word], total: f64,
                      language: &str, supplied_starts: Option<&[f64]>, min_len: f64) -> Vec<SceneTiming> {
    if scene_texts.is_empty() { return Vec::new(); }
    let mut starts = if let Some(s) = supplied_starts {
        s.iter().copied().take(scene_texts.len()).collect::<Vec<_>>()
    } else {
        let mut idx = 0usize;
        scene_texts.iter().map(|text| {
            let start = words.get(idx).map(|w| w.start).unwrap_or(0.0);
            idx += tokenize(text, language).len();
            start
        }).collect()
    };
    if starts.is_empty() { return Vec::new(); }
    if starts.len() < scene_texts.len() {
        let last = *starts.last().unwrap_or(&0.0);
        starts.resize(scene_texts.len(), last);
    }
    starts[0] = 0.0;
    let safe_total = total.max(0.0);
    let mut last = 0.0f64;
    for value in &mut starts {
        *value = if value.is_finite() { value.clamp(last, safe_total) } else { last };
        last = *value;
    }
    let mut merged: Vec<SceneTiming> = Vec::new();
    for (i, start) in starts.iter().copied().enumerate() {
        let end = starts.get(i + 1).copied().unwrap_or(safe_total).max(start);
        if let Some(prev) = merged.last_mut() {
            if prev.duration() < min_len { prev.end = end; continue; }
        }
        merged.push(SceneTiming { index: i, start, end, part: 0 });
    }
    if merged.len() > 1 && merged.last().is_some_and(|s| s.duration() < min_len) {
        let last = merged.pop().unwrap();
        merged.last_mut().unwrap().end = last.end;
    }
    merged
}

pub fn split_shots(timeline: &[SceneTiming], words: &[Word], max_len: f64, min_len: f64) -> Vec<SceneTiming> {
    if max_len <= 0.0 { return timeline.to_vec(); }
    let mut out = Vec::new();
    for scene in timeline {
        let mut count = (scene.duration() / max_len - 1e-6).ceil().max(0.0) as usize;
        if count <= 1 || scene.duration() < 2.0 * min_len { out.push(scene.clone()); continue; }
        count = count.min((scene.duration() / min_len).floor() as usize);
        let candidates: Vec<(f64, f64)> = words.iter().enumerate().filter_map(|(i,w)| {
            if w.start >= scene.start + min_len && w.start <= scene.end - min_len {
                let pause = if i > 0 { w.start - words[i-1].end } else { 0.0 };
                Some((w.start, pause))
            } else { None }
        }).collect();
        let mut cuts = Vec::new();
        let mut prev = scene.start;
        for j in 1..count {
            let ideal = scene.start + scene.duration() * j as f64 / count as f64;
            let required_after = min_len * (count - j) as f64;
            let best = candidates.iter().filter(|(t,_)| *t-prev >= min_len && scene.end-*t >= required_after)
                .min_by(|a,b| {
                    let score = |c: &(f64,f64)| (c.0-ideal).abs() - 0.8f64.min(2.0*c.1.max(0.0));
                    score(a).total_cmp(&score(b))
                }).map(|c| c.0);
            let cut = best.or({
                if ideal-prev >= min_len && scene.end-ideal >= required_after { Some(ideal) } else { None }
            });
            if let Some(t) = cut { cuts.push(t); prev=t; }
        }
        let mut bounds = Vec::with_capacity(cuts.len()+2);
        bounds.push(scene.start); bounds.extend(cuts); bounds.push(scene.end);
        for (part, pair) in bounds.windows(2).enumerate() {
            out.push(SceneTiming { index: scene.index, start: pair[0], end: pair[1], part });
        }
    }
    out
}

pub fn caption_chunks(words: &[Word], max_words: usize, max_chars: usize, total: Option<f64>) -> Vec<CaptionChunk> {
    let limit = total.map(|v| v.max(0.0));
    let mut clean = Vec::new();
    let mut cursor = 0.0f64;
    for word in words {
        if !word.start.is_finite() || !word.end.is_finite() { continue; }
        let mut start = word.start.max(cursor).max(0.0);
        let mut end = word.end.max(start + 0.04);
        if let Some(limit) = limit {
            if start >= limit { break; }
            start = start.min((limit - 0.04).max(0.0));
            end = end.min(limit);
            if end <= start { continue; }
        }
        let mut w = word.clone(); w.start = start; w.end = end;
        cursor = end; clean.push(w);
    }
    let mut chunks: Vec<CaptionChunk> = Vec::new();
    let mut current: Vec<Word> = Vec::new();
    for word in clean {
        if let Some(last) = current.last() {
            let gap = word.start-last.end;
            let chars = current.iter().map(|w| w.text.chars().count()+1).sum::<usize>()
                - 1 + word.text.chars().count();
            if current.len() >= max_words || chars > max_chars || gap > 0.45 || word.speaker != last.speaker {
                let start=current.first().unwrap().start; let end=current.last().unwrap().end;
                chunks.push(CaptionChunk { words: std::mem::take(&mut current), start, end });
            }
        }
        let flush = word.text.chars().last().is_some_and(|c| ".!?;:".contains(c))
            || (word.text.ends_with(',') && current.len() >= 2);
        current.push(word);
        if flush {
            let start=current.first().unwrap().start; let end=current.last().unwrap().end;
            chunks.push(CaptionChunk { words: std::mem::take(&mut current), start, end });
        }
    }
    if !current.is_empty() {
        let start=current.first().unwrap().start; let end=current.last().unwrap().end;
        chunks.push(CaptionChunk { words: current, start, end });
    }
    for i in 0..chunks.len().saturating_sub(1) {
        let next = chunks[i+1].start;
        if next-chunks[i].end < 0.6 { chunks[i].end=next; } else { chunks[i].end+=0.25; }
    }
    if let Some(last) = chunks.last_mut() {
        last.end = (last.end+0.4).min(limit.unwrap_or(f64::INFINITY));
    }
    chunks
}

pub fn srt(chunks: &[CaptionChunk]) -> String {
    fn timestamp(t: f64) -> String {
        let ms = (t.max(0.0)*1000.0).round() as u64;
        let h=ms/3_600_000; let m=(ms%3_600_000)/60_000;
        let s=(ms%60_000)/1000; let milli=ms%1000;
        format!("{h:02}:{m:02}:{s:02},{milli:03}")
    }
    let mut out=String::new();
    for (i, chunk) in chunks.iter().enumerate() {
        out.push_str(&format!("{}\n{} --> {}\n{}\n\n", i+1, timestamp(chunk.start), timestamp(chunk.end), chunk.text()));
    }
    out
}

#[cfg(test)]
mod transfer_timing_tests{
 use super::*;
 #[test]fn timing_rounding_matches_python_ties_to_even(){
  assert_eq!(round3(1.2345),1.234);assert_eq!(round3(1.2355),1.236);
 }
 #[test]fn transfers_aligner_times_to_exact_script_tokens(){
  let tokens=vec!["Hello,".to_owned(),"world!".to_owned()];
  let timed=vec![Word{text:"hello".into(),start:0.2,end:0.5,speaker:"B".into()},Word{text:"world".into(),start:0.6,end:1.0,speaker:"B".into()}];
  let out=transfer_timings(&tokens,&timed,1.2);
  assert_eq!(out.iter().map(|word|word.text.as_str()).collect::<Vec<_>>(),vec!["Hello,","world!"]);
  assert_eq!(out[0].start,0.2);assert_eq!(out[1].end,1.0);assert_eq!(out[0].speaker,"B");
 }
 #[test]fn interpolates_split_aligner_numbers_between_matched_words(){
  let tokens=vec!["There".into(),"are".into(),"1,000".into(),"people.".into()];
  let timed=vec![
   Word{text:"There".into(),start:0.0,end:0.2,speaker:"A".into()},
   Word{text:"are".into(),start:0.22,end:0.35,speaker:"A".into()},
   Word{text:"one".into(),start:0.36,end:0.48,speaker:"A".into()},
   Word{text:"thousand".into(),start:0.49,end:0.72,speaker:"A".into()},
   Word{text:"people".into(),start:0.74,end:1.0,speaker:"A".into()}];
  let out=transfer_timings(&tokens,&timed,1.1);
  assert_eq!(out.len(),4);assert_eq!(out[2].text,"1,000");assert!(out[2].start>=out[1].start);assert!(out[2].end<=out[3].end);
 }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn anchored_timings_pin_sentence_ends_to_real_silences(){
        let tokens=vec!["This".into(),"works.".into(),"Next".into(),"line.".into()];
        let (words,pinned)=anchored_timings(&tokens,5.0,&[(2.0,2.5)]);
        assert!(pinned>=1);
        assert!((words[1].end-2.0).abs()<0.01);
        assert!((words[2].start-2.5).abs()<0.01);
        assert!(words.last().unwrap().end<=5.0);
    }
    #[test] fn estimates_monotonic_words() {
        let words=tokenize("Rust makes processing faster.", "en");
        let timed=estimate_timings(&words, 3.0, 0.05, 0.15);
        assert_eq!(timed.len(), 4);
        assert!(timed.windows(2).all(|w| w[0].start <= w[1].start));
    }
    #[test] fn timeline_merges_tiny_scenes() {
        let scenes=vec!["one".into(),"two".into(),"three".into()];
        let result=scene_timeline(&scenes, &[], 4.0, "en", Some(&[0.0,0.3,2.0]), 1.2);
        assert_eq!(result.len(), 2);
        assert_eq!(result[0].end, 2.0);
    }
    #[test] fn captions_respect_word_limit() {
        let tokens=tokenize("one two three four five", "en");
        let words=estimate_timings(&tokens, 4.0, 0.0, 0.0);
        let chunks=caption_chunks(&words, 2, 24, Some(4.0));
        assert!(chunks.iter().all(|c| c.words.len() <= 2));
    }
    #[test] fn cjk_tokenizer_groups_characters() {
        assert_eq!(tokenize("你好世界朋友", "zh").len(), 2);
    }
}
