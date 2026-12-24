//! Native clip-planning primitives shared by the clipper pipeline.
//! These helpers are deterministic and dependency-free so they also work on Termux.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct TimedWord {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct SentenceSpan {
    pub start: f64,
    pub end: f64,
    pub text: String,
    pub word_start: usize,
    pub word_end: usize,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct RetimedSpan {
    pub source_start: f64,
    pub source_end: f64,
    pub output_start: f64,
    pub output_end: f64,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct ZoomPoint {
    pub time: f64,
    pub x: f64,
    pub y: f64,
    pub scale: f64,
}

fn is_filler(text: &str) -> bool {
    let clean=text.to_lowercase().chars().filter(|c|c.is_alphanumeric()).collect::<String>();
    matches!(clean.as_str(),"um"|"umm"|"uh"|"uhh"|"uhm"|"erm"|"er"|"hmm"|"mm"|"mhm"|"eh"|"ehm"|"äh"|"ähm"|"euh"|"hum")
}

/// Deterministic clip title from the first spoken sentence, matching the Python no-LLM fallback.
pub fn title_from_words(words:&[TimedWord])->String{
 let mut selected=Vec::new();
 for word in words{
  let text=word.text.trim();
  if selected.is_empty()&&is_filler(text){continue;}
  if !text.is_empty(){selected.push(text);}
  if text.chars().last().is_some_and(|c|".!?".contains(c))||selected.len()>=16{break;}
 }
 let raw=selected.join(" ");
 let mut title=raw.chars().take(60).collect::<String>().trim_end_matches([' ', ',', '.']).to_owned();
 if let Some(first)=title.chars().next(){
  let upper=first.to_uppercase().collect::<String>();
  title.replace_range(..first.len_utf8(),&upper);
 }
 title
}
/// Retiming source word timestamps through the exact kept ranges used by FFmpeg.
pub fn retime_words(words:&[TimedWord],keep:&[(f64,f64)])->Vec<TimedWord>{
 let mut out=Vec::new();let mut index=0usize;let mut removed=0.0;
 for word in words{
  while index<keep.len()&&word.start>=keep[index].1{index+=1;}
  if index>=keep.len(){break;}
  let (a,b)=keep[index];
  if word.start<a-0.02{continue;}
  removed=a-keep.iter().take(index).map(|(x,y)|(y-x).max(0.0)).sum::<f64>();
  let start=((word.start-removed).max(0.0)*1000.0).round()/1000.0;
  let end=((word.end.min(b)-removed).max(start)*1000.0).round()/1000.0;
  if end>start{out.push(TimedWord{start,end,text:word.text.clone()});}
 }
 out
}
/// Toggle a restrained punch-in at sentence boundaries, never more often than two seconds.
pub fn sentence_zoom_plan(words:&[TimedWord],duration:f64,zoom:f64,min_seconds:f64)->Vec<(f64,f64)>{
 let zoom=if zoom.is_finite(){zoom.clamp(1.0,1.2)}else{1.12};
 let mut plan=vec![(0.0_f64,1.0_f64)];let mut level: f64=1.0;let mut last: f64=0.0;
 for pair in words.windows(2){
  let previous=&pair[0];let word=&pair[1];
  let punctuation=previous.text.trim_end().chars().last().is_some_and(|c|".!?".contains(c));
  let sentence=punctuation||word.start-previous.end>0.45;
  if sentence&&word.start-last>=min_seconds&&duration-word.start>=min_seconds{
   level=if (level-1.0).abs()<0.001{zoom}else{1.0};
   let time=(word.start-0.05).max(0.0);plan.push(((time*1000.0).round()/1000.0,level));last=time;
  }
 }
 plan
}
fn srt_timestamp(seconds:f64)->String{
 let millis=(seconds.max(0.0)*1000.0).round() as u64;
 format!("{:02}:{:02}:{:02},{:03}",millis/3_600_000,(millis/60_000)%60,(millis/1000)%60,millis%1000)
}
/// Word-aligned clip captions in short, readable groups, using the post-cut timeline.
pub fn captions_srt_from_words(words:&[TimedWord],max_words:usize)->String{
 let limit=max_words.clamp(1,6);let mut groups=Vec::<Vec<&TimedWord>>::new();let mut current=Vec::new();
 for word in words{
  if word.text.trim().is_empty(){continue;}
  let split=current.last().is_some_and(|previous:&&TimedWord|{
   let punctuation=previous.text.trim_end().chars().last().is_some_and(|c|".!?".contains(c));
   punctuation||word.start-previous.end>0.75||word.end-current[0].start>2.8
  });
  if split||current.len()>=limit{if !current.is_empty(){groups.push(std::mem::take(&mut current));}}
  current.push(word);
 }
 if !current.is_empty(){groups.push(current);}
 let mut out=String::new();
 for (index,group) in groups.iter().enumerate(){
  let text=group.iter().map(|w|w.text.trim()).collect::<Vec<_>>().join(" ");
  out.push_str(&format!("{}\n{} --> {}\n{}\n\n",index+1,srt_timestamp(group[0].start),srt_timestamp(group.last().unwrap().end),text));
 }
 out
}
/// FFmpeg zoompan filter expression matching the Python clipper's piecewise sentence zoom.
pub fn sentence_zoom_filter(plan:&[(f64,f64)],width:u32,height:u32,fps:u32)->String{
 if plan.len()<2{return String::new();}
 let mut expression=format!("{:.3}",plan.last().unwrap().1);
 for index in (0..plan.len()-1).rev(){
  expression=format!("if(lt(it,{:.3}),{:.3},{expression})",plan[index+1].0,plan[index].1);
 }
 format!(",zoompan=z='{expression}':x='iw/2-(iw/zoom/2)':y='(ih-ih/zoom)*0.4':d=1:s={width}x{height}:fps={fps},setsar=1")
}
/// Match Python clipper keep_ranges: trim dead lead/tail, shrink long pauses, and remove
/// filler words together with their surrounding pause. Every edge is snapped to a frame.
pub fn keep_ranges(words:&[TimedWord],duration:f64,fps:u32,max_pause:f64,pad:f64)->Vec<(f64,f64)>{
    if !duration.is_finite()||duration<=0.0{return Vec::new();}
    if words.is_empty()||fps==0{return vec![(0.0,duration)];}
    let mut ordered=words.iter().filter(|w|w.start.is_finite()&&w.end.is_finite()&&w.end>w.start)
        .cloned().collect::<Vec<_>>();
    ordered.sort_by(|a,b|a.start.total_cmp(&b.start));
    let spoken=ordered.iter().filter(|w|!is_filler(&w.text)).collect::<Vec<_>>();
    if spoken.is_empty(){return vec![(0.0,duration)];}
    let max_pause=if max_pause.is_finite(){max_pause.max(0.2)}else{0.6};
    let pad=if pad.is_finite(){pad.max(0.0)}else{0.15};
    let mut cuts=Vec::<(f64,f64)>::new();
    if spoken[0].start>2.0*pad{cuts.push((0.0,spoken[0].start-pad));}
    for pair in spoken.windows(2){
        let a=pair[0];let b=pair[1];let gap=b.start-a.end;
        let has_filler=ordered.iter().any(|w|is_filler(&w.text)&&a.end<=w.start&&w.start<b.start);
        if gap>max_pause||(has_filler&&gap>2.0*pad){cuts.push((a.end+pad,b.start-pad));}
    }
    let tail=(spoken.last().unwrap().end+0.25).min(duration);
    if duration-tail>1.0/fps as f64{cuts.push((tail,duration));}
    if cuts.is_empty(){return vec![(0.0,duration)];}
    let snap=|t:f64|(((t*fps as f64).round()/fps as f64)*1_000_000.0).round()/1_000_000.0;
    let end=(((duration*fps as f64+1e-6).floor()/fps as f64)*1_000_000.0).round()/1_000_000.0;
    let mut kept=Vec::new();let mut cursor=0.0;
    cuts.sort_by(|a,b|a.0.total_cmp(&b.0));
    for (a,b) in cuts{
        let a=snap(a).clamp(0.0,end);let b=snap(b).clamp(a,end);
        if b-a<1.0/fps as f64||a<cursor{continue;}
        if a-cursor>=2.0/fps as f64{kept.push((cursor,a));}
        cursor=b;
    }
    if end-cursor>=2.0/fps as f64{kept.push((cursor,end));}
    if kept.is_empty(){vec![(0.0,duration)]}else{kept}
}

/// Build sentence boundaries from word timestamps, splitting on punctuation, pauses,
/// or a maximum word count. Invalid/out-of-order words are ignored.
pub fn sentence_spans(words: &[TimedWord], max_words: usize, pause_seconds: f64) -> Vec<SentenceSpan> {
    let max_words = max_words.max(1);
    let pause_seconds = if pause_seconds.is_finite() { pause_seconds.max(0.1) } else { 0.9 };
    let mut out = Vec::new();
    let mut begin = 0usize;
    let mut valid: Vec<(usize, &TimedWord)> = Vec::new();
    for (index, word) in words.iter().enumerate() {
        if !word.start.is_finite() || !word.end.is_finite() || word.start < 0.0 || word.end <= word.start {
            continue;
        }
        if let Some((_, last)) = valid.last() {
            if word.start < last.start { continue; }
        }
        valid.push((index, word));
    }
    while begin < valid.len() {
        let mut end = begin + 1;
        while end < valid.len() && end - begin < max_words {
            let current = valid[end - 1].1;
            let next = valid[end].1;
            let terminal = current.text.trim_end().chars().last().is_some_and(|c| matches!(c, '.' | '!' | '?'));
            if terminal || next.start - current.end >= pause_seconds { break; }
            end += 1;
        }
        let slice = &valid[begin..end];
        let text = slice.iter().map(|(_, w)| w.text.trim()).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ");
        if !text.is_empty() {
            out.push(SentenceSpan { start: slice[0].1.start, end: slice[slice.len()-1].1.end,
                text, word_start: slice[0].0, word_end: slice[slice.len()-1].0 + 1 });
        }
        begin = end;
    }
    out
}

/// Snap a proposed clip to nearby complete sentence boundaries without exceeding the
/// source duration. The original edge is retained when no boundary is within tolerance.
pub fn snap_to_sentences(start: f64, end: f64, duration: f64, sentences: &[SentenceSpan], tolerance: f64) -> (f64, f64) {
    if !start.is_finite() || !end.is_finite() || !duration.is_finite() || duration <= 0.0 || end <= start {
        return (0.0, 0.0);
    }
    let tol = if tolerance.is_finite() { tolerance.max(0.0) } else { 1.25 };
    let mut s = start.clamp(0.0, duration);
    let mut e = end.clamp(s, duration);
    if let Some(best) = sentences.iter().map(|v| v.start).filter(|v| (*v-s).abs() <= tol)
        .min_by(|a,b| (a-s).abs().total_cmp(&(b-s).abs())) { s = best; }
    if let Some(best) = sentences.iter().map(|v| v.end).filter(|v| (*v-e).abs() <= tol)
        .min_by(|a,b| (a-e).abs().total_cmp(&(b-e).abs())) { e = best; }
    if e <= s { (start.clamp(0.0,duration), end.clamp(0.0,duration)) } else { (s,e) }
}

/// Build a compact edit decision list that removes isolated filler words while retaining
/// a small context pad. Adjacent retained spans are coalesced; no output time gaps remain.
pub fn filler_aware_retime(words: &[TimedWord], source_start: f64, source_end: f64, pad: f64) -> Vec<RetimedSpan> {
    if !source_start.is_finite() || !source_end.is_finite() || source_end <= source_start { return Vec::new(); }
    let pad = if pad.is_finite() { pad.clamp(0.0, 0.5) } else { 0.12 };
    let mut cuts: Vec<(f64,f64)> = words.iter().filter(|w| is_filler(&w.text))
        .filter_map(|w| {
            let a = (w.start-pad).max(source_start);
            let b = (w.end+pad).min(source_end);
            if a.is_finite() && b.is_finite() && b > a { Some((a,b)) } else { None }
        }).collect();
    cuts.sort_by(|a,b| a.0.total_cmp(&b.0));
    let mut merged: Vec<(f64,f64)> = Vec::new();
    for cut in cuts {
        if let Some(last) = merged.last_mut() {
            if cut.0 <= last.1 { last.1 = last.1.max(cut.1); continue; }
        }
        merged.push(cut);
    }
    let mut kept = Vec::new();
    let mut cursor = source_start;
    for (a,b) in merged {
        if a > cursor { kept.push((cursor,a)); }
        cursor = cursor.max(b);
    }
    if cursor < source_end { kept.push((cursor,source_end)); }
    let mut output = 0.0;
    kept.into_iter().filter(|(a,b)| b-a >= 0.04).map(|(a,b)| {
        let len = b-a;
        let row = RetimedSpan { source_start:a, source_end:b, output_start:output, output_end:output+len };
        output += len;
        row
    }).collect()
}

/// Generate smooth, bounded piecewise crop keyframes from detected normalized face centres.
/// Missing detections are interpolated; extreme jumps are damped to avoid distracting motion.
pub fn piecewise_zoom_plan(samples: &[(f64,f64,f64)], duration: f64, base_scale: f64) -> Vec<ZoomPoint> {
    if !duration.is_finite() || duration <= 0.0 { return Vec::new(); }
    let scale = if base_scale.is_finite() { base_scale.clamp(1.0,1.35) } else { 1.08 };
    if samples.is_empty() { return vec![ZoomPoint { time:0.0, x:0.5, y:0.5, scale }, ZoomPoint { time:duration, x:0.5, y:0.5, scale }]; }
    let mut ordered = samples.iter().filter(|(t,x,y)| t.is_finite() && x.is_finite() && y.is_finite())
        .map(|(t,x,y)| (t.clamp(0.0,duration),x.clamp(0.0,1.0),y.clamp(0.0,1.0))).collect::<Vec<_>>();
    ordered.sort_by(|a,b| a.0.total_cmp(&b.0));
    let mut out = Vec::new();
    let mut last = (0.5,0.5);
    for (time,x,y) in ordered {
        let dx = (x-last.0).clamp(-0.18,0.18);
        let dy = (y-last.1).clamp(-0.18,0.18);
        last = ((last.0+dx).clamp(0.12,0.88),(last.1+dy).clamp(0.12,0.88));
        out.push(ZoomPoint { time, x:last.0, y:last.1, scale });
    }
    if out.first().is_some_and(|p| p.time > 0.0) {
        let first = out[0].clone();
        out.insert(0,ZoomPoint { time:0.0, ..first });
    }
    if out.last().is_some_and(|p| p.time < duration) {
        let last = out.last().cloned().unwrap();
        out.push(ZoomPoint { time:duration, ..last });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keep_ranges_remove_filler_and_long_pauses_on_frame_boundaries(){
        let words=vec![
            TimedWord{start:0.4,end:0.8,text:"Hello".into()},
            TimedWord{start:1.0,end:1.2,text:"um".into()},
            TimedWord{start:1.7,end:2.0,text:"there.".into()},
            TimedWord{start:3.2,end:3.5,text:"Again.".into()},
        ];
        let ranges=keep_ranges(&words,4.0,30,0.6,0.15);
        assert!(ranges.len()>=2);
        assert!(ranges.iter().all(|(a,b)|((*a*30.0).round()-*a*30.0).abs()<1e-6&&*b>*a));
    }
    #[test]
    fn sentence_split_and_snap() {
        let words = vec![
            TimedWord{start:0.0,end:0.3,text:"Hello.".into()},
            TimedWord{start:0.4,end:0.7,text:"Next".into()},
            TimedWord{start:0.8,end:1.1,text:"part.".into()},
        ];
        let spans = sentence_spans(&words,30,0.9);
        assert_eq!(spans.len(),2);
        assert_eq!(snap_to_sentences(0.2,1.0,5.0,&spans,0.5),(0.0,1.1));
    }
    #[test]
    fn filler_removal_keeps_contiguous_output_clock() {
        let words = vec![TimedWord{start:1.0,end:1.2,text:"um".into()}];
        let plan = filler_aware_retime(&words,0.0,3.0,0.1);
        assert_eq!(plan.len(),2);
        assert!((plan[1].output_start-plan[0].output_end).abs()<1e-9);
    }
    #[test]
    fn zoom_is_bounded_and_has_endpoints() {
        let plan = piecewise_zoom_plan(&[(1.0,0.9,0.1),(2.0,0.1,0.9)],3.0,1.1);
        assert_eq!(plan.first().unwrap().time,0.0);
        assert_eq!(plan.last().unwrap().time,3.0);
        assert!(plan.iter().all(|p| (0.12..=0.88).contains(&p.x)));
    }
}
