//! Evidence-backed creator learning snapshot, ported from Python learning.py / analytics.py.
use crate::history::History;
use serde_json::{json,Value};
use std::collections::BTreeMap;

const META_KEY:&str="learning_report";
const NOTES_KEY:&str="learning_notes";
const PYTHON_META_KEY:&str="creator_learning_v1";
const PYTHON_NOTES_KEY:&str="creator_manual_notes_v1";

fn num(v:&Value,k:&str)->f64{v.get(k).and_then(Value::as_f64).or_else(||v.get(k).and_then(Value::as_i64).map(|n|n as f64)).unwrap_or(0.0)}
fn text(v:&Value,k:&str)->String{v.get(k).and_then(Value::as_str).unwrap_or("").to_owned()}
fn python_round(value:f64,places:u32)->f64{
 let factor=10_f64.powi(places as i32);let scaled=value*factor;let floor=scaled.floor();let fraction=scaled-floor;
 let rounded=if fraction<0.5{floor}else if fraction>0.5{floor+1.0}else if (floor as i64)%2==0{floor}else{floor+1.0};
 rounded/factor
}
fn comma_count(value:u64)->String{
 let mut digits=value.to_string();let mut index=digits.len() as isize-3;
 while index>0{digits.insert(index as usize,',');index-=3;}digits
}
fn median(mut values:Vec<f64>)->Option<f64>{if values.is_empty(){return None;}values.sort_by(f64::total_cmp);let n=values.len();Some(if n%2==1{values[n/2]}else{(values[n/2-1]+values[n/2])/2.0})}
fn ranks(values:&[f64])->Vec<f64>{
 let mut order=(0..values.len()).collect::<Vec<_>>();order.sort_by(|a,b|values[*a].total_cmp(&values[*b]));
 let mut out=vec![0.0;values.len()];let mut i=0;
 while i<order.len(){let mut j=i;while j+1<order.len()&&values[order[j+1]]==values[order[i]]{j+=1;}
  let rank=(i+j) as f64/2.0+1.0;for k in i..=j{out[order[k]]=rank;}i=j+1;
 }out
}
fn spearman(x:&[f64],y:&[f64])->Option<f64>{
 if x.len()!=y.len()||x.len()<3{return None;}let a=ranks(x);let b=ranks(y);let n=a.len() as f64;
 let ma=a.iter().sum::<f64>()/n;let mb=b.iter().sum::<f64>()/n;
 let cov=a.iter().zip(&b).map(|(x,y)|(x-ma)*(y-mb)).sum::<f64>();
 let sx=a.iter().map(|v|(v-ma).powi(2)).sum::<f64>().sqrt();let sy=b.iter().map(|v|(v-mb).powi(2)).sum::<f64>().sqrt();
 if sx==0.0||sy==0.0{None}else{Some(python_round(cov/(sx*sy),3))}
}
fn local_hour(row:&Value,timezone:&str)->Option<u32>{
 let raw=row.get("publish_at").and_then(Value::as_str).filter(|v|!v.trim().is_empty())
  .or_else(||row.get("uploaded_at").and_then(Value::as_str))?;
 let dt=chrono::DateTime::parse_from_rfc3339(raw).ok()?;
 if !timezone.is_empty(){if let Ok(tz)=timezone.parse::<chrono_tz::Tz>(){return Some(dt.with_timezone(&tz).hour());}}
 Some(dt.with_timezone(&chrono::Local).hour())
}
use chrono::Timelike;

fn is_mature(row:&Value,now:&chrono::DateTime<chrono::Utc>)->bool{
 row.get("publish_at").filter(|v|!v.is_null()).or_else(||row.get("uploaded_at")).and_then(Value::as_str).and_then(|v|chrono::DateTime::parse_from_rfc3339(v).ok())
  .is_some_and(|t|now.signed_duration_since(t.with_timezone(&chrono::Utc)).num_hours()>=48)
}
fn creative(row:&Value,history:&History)->Value{
 let id=row.get("id").and_then(Value::as_i64).unwrap_or(0);
 // Python analytics reads the saved folder artifacts. Prefer those files so legacy
 // Python-created videos keep contributing evidence after switching to the Rust engine.
 let from_file=|name:&str|->Option<Value>{
  let folder=row.get("folder").and_then(Value::as_str).filter(|v|!v.trim().is_empty())?;
  let path=std::path::Path::new(folder).join(name);
  std::fs::read_to_string(path).ok().and_then(|raw|serde_json::from_str::<Value>(&raw).ok())
 };
 let script=from_file("script.json").or_else(||history.get_meta(&format!("video_{id}_script")).ok().flatten().and_then(|v|serde_json::from_str::<Value>(&v).ok())).unwrap_or(Value::Null);
 let metadata=from_file("metadata.json").or_else(||history.get_meta(&format!("video_{id}_metadata")).ok().flatten().and_then(|v|serde_json::from_str::<Value>(&v).ok())).unwrap_or(Value::Null);
 let scenes=script.get("scenes").and_then(Value::as_array).cloned().unwrap_or_default();
 let narration=scenes.iter().filter_map(|scene|scene.as_object().map(|_|scene.get("narration").and_then(Value::as_str).unwrap_or("").trim())).collect::<Vec<_>>();
 let hook=narration.first().copied().unwrap_or("");
 let ending=narration.last().copied().unwrap_or("");
 let sources=metadata.get("visual_sources").and_then(Value::as_array).map(|items|items.iter().filter_map(Value::as_str).map(str::to_owned).collect::<Vec<_>>())
  .unwrap_or_else(||metadata.get("visuals").and_then(Value::as_array).into_iter().flatten()
   .filter_map(|v|v.get("source").and_then(Value::as_str).map(str::to_owned)).collect::<Vec<_>>());
 let queries=scenes.iter().filter_map(|s|s.get("search_query").and_then(Value::as_str)).map(str::trim).filter(|v|!v.is_empty()).take(4).map(|v|v.chars().take(100).collect::<String>()).collect::<Vec<_>>();
 let prompts=scenes.iter().filter_map(|s|s.get("image_prompt").and_then(Value::as_str)).map(str::trim).filter(|v|!v.is_empty()).take(2).map(|v|v.chars().take(130).collect::<String>()).collect::<Vec<_>>();
 json!({"hook":hook.chars().take(120).collect::<String>(),"ending":ending.chars().take(120).collect::<String>(),
  "scene_count":narration.len(),"visual_coverage":metadata.get("visual_coverage_percent").cloned().unwrap_or(Value::Null),
  "visual_sources":sources.into_iter().take(8).collect::<Vec<_>>(),"visual_queries":queries,"visual_prompts":prompts})
}

fn creative_insights(rows:&[&Value],history:&History,limit:usize)->String{
 let mut ranked=rows.iter().copied().filter(|r|r.get("views").is_some_and(|v|!v.is_null())).collect::<Vec<_>>();
 if ranked.len()<3{return String::new();}
 ranked.sort_by(|a,b|crate::analytics::score(b).total_cmp(&crate::analytics::score(a)));
 let best_count=limit.min((ranked.len()/2).max(1));
 let best=ranked.iter().take(best_count).copied().collect::<Vec<_>>();
 let best_ids=best.iter().filter_map(|r|r["id"].as_i64()).collect::<std::collections::HashSet<_>>();
 let lower=ranked.iter().rev().filter(|r|r["id"].as_i64().map_or(true,|id|!best_ids.contains(&id))).take(limit).copied().collect::<Vec<_>>();
 let describe=|row:&&Value,label:&str|{
  let item=creative(row,history);let views=num(row,"views").max(0.0);let likes=num(row,"likes").max(0.0);let comments=num(row,"comments").max(0.0);
  let engagement=if views>0.0{100.0*(likes+comments)/views}else{0.0};
  let retention=row.get("average_view_percentage").and_then(Value::as_f64);
  let retention_text=retention.map(|v|format!("avg viewed {v:.1}%{}{}",row.get("average_view_duration").and_then(Value::as_f64).map(|d|format!(" ({d:.1}s average view)")).unwrap_or_default(),
   if v>=75.0{" — strong average consumption among viewers, not proof of low swipe-away"}else if v<45.0{" — investigate pacing and clarity; drop-off point unknown"}else{""}))
   .unwrap_or_else(||"average-view metrics unavailable".into());
  let title=text(row,"title");let topic=text(row,"topic");let style=text(row,"style");
  let topic=if topic.is_empty(){text(row,"subject")}else{topic};
  let topic=topic.chars().take(90).collect::<String>();
  let mut line=format!("- {label}: \"{}\" | format={} | topic={} | {} views | {:.2}% likes+comments per view | {}",
   if title.is_empty(){"Untitled"}else{&title},if style.is_empty(){"unknown"}else{&style},if topic.is_empty(){"unknown"}else{&topic},comma_count(views.max(0.0) as u64),engagement,retention_text);
  for (label,key) in [("Opening","hook"),("Ending","ending")]{
   if let Some(value)=item.get(key).and_then(Value::as_str).filter(|v|!v.is_empty()){line.push_str(&format!("\n  {label}: \"{value}\""));}
  }
  let scenes=item["scene_count"].as_u64().unwrap_or(0);if scenes>0{line.push_str(&format!("\n  Saved creative plan: {scenes} scenes"));}
  if let Some(coverage)=item.get("visual_coverage").filter(|v|!v.is_null()){line.push_str(&format!("; visual coverage {coverage}%"));}
  if let Some(values)=item.get("visual_sources").and_then(Value::as_array){let values=values.iter().filter_map(Value::as_str).take(8).collect::<Vec<_>>();if !values.is_empty(){line.push_str(&format!("; asset sources={}",values.join(", ")));}}
  for (label,key) in [("Visual search examples","visual_queries"),("Visual prompt examples","visual_prompts")]{
   if let Some(values)=item.get(key).and_then(Value::as_array){let values=values.iter().filter_map(Value::as_str).take(4).collect::<Vec<_>>();if !values.is_empty(){line.push_str(&format!("\n  {label}: {}",values.join("; ")));}}
  }
  line
 };
 let mut out=vec!["CHANNEL CREATIVE EVIDENCE (mature videos with saved performance data):".to_owned(),
  "Higher-performing examples by the existing channel performance signal:".to_owned()];
 out.extend(best.iter().map(|r|describe(r,"Higher performer")));
 if !lower.is_empty(){out.push("Lower-performing examples for contrast:".into());out.extend(lower.iter().map(|r|describe(r,"Lower performer")));}
 out.push("How to use this evidence: compare like with like (same format, topic family and similar runtime); look for patterns repeated across multiple videos; use strong openings as craft examples, never copy their wording or subject. A high average-view percentage with modest views makes title, packaging and first-frame testing a hypothesis, not a proven swipe-away diagnosis. Low average-view percentage warrants checking pacing, clarity and payoff, but only a Studio retention graph can identify the exact second viewers leave. Visual evidence is saved scene search/prompt and asset-coverage metadata, not direct inspection of image pixels. Treat one-video conclusions as hypotheses and preserve factual accuracy and novelty.".into());
 out.join("\n")
}

/// Build and persist the full local learning snapshot. Network syncing is performed by the caller.
pub fn refresh(history:&History,timezone:&str)->Value{refresh_with_stats(history,timezone,0)}
pub fn refresh_with_stats(history:&History,timezone:&str,stats_updated:usize)->Value{
 // Python refresh_learning counts only the latest 1,000 uploads, but its mature
 // performance sample comes from History.results() across the complete database.
 let rows=history.recent(1000).unwrap_or_default();
 let uploaded=rows.iter().filter(|r|!text(r,"youtube_id").is_empty()).cloned().collect::<Vec<_>>();
 let mature_rows=history.results(48).unwrap_or_default();
 let mature=mature_rows.iter().collect::<Vec<_>>();
 let scored=mature.iter().filter(|r|r.get("score").is_some_and(|v|!v.is_null())&&r.get("views").is_some_and(|v|!v.is_null())).copied().collect::<Vec<_>>();
 let retention=scored.iter().filter(|r|r.get("average_view_percentage").is_some_and(|v|!v.is_null())).copied().collect::<Vec<_>>();
 let score_views=if scored.len()>=5{spearman(&scored.iter().map(|r|num(r,"score")).collect::<Vec<_>>(),&scored.iter().map(|r|num(r,"views")).collect::<Vec<_>>())}else{None};
 let score_retention=if retention.len()>=5{spearman(&retention.iter().map(|r|num(r,"score")).collect::<Vec<_>>(),&retention.iter().map(|r|num(r,"average_view_percentage")).collect::<Vec<_>>())}else{None};
 let mut styles:BTreeMap<String,Vec<&Value>>=BTreeMap::new();let mut topics:BTreeMap<String,Vec<&Value>>=BTreeMap::new();let mut hours:BTreeMap<u32,Vec<f64>>=BTreeMap::new();
 for r in &mature{
  styles.entry(if text(r,"style").is_empty(){"other".into()}else{text(r,"style")}).or_default().push(r);
  let topic=text(r,"topic");let topic=if topic.trim().is_empty(){text(r,"subject")}else{topic};if !topic.trim().is_empty(){topics.entry(topic.to_lowercase()).or_default().push(r);}
  if let Some(h)=local_hour(r,timezone){hours.entry(h).or_default().push(num(r,"views"));}
 }
 let mut style_rows=styles.into_iter().map(|(name,items)|{
  let views=items.iter().map(|r|num(r,"views")).collect::<Vec<_>>();
  let engagement=items.iter().map(|r|crate::analytics::engagement(r)).collect::<Vec<_>>();
  let retention=items.iter().filter(|r|r.get("average_view_percentage").is_some_and(|v|!v.is_null())).map(|r|num(r,"average_view_percentage")).collect::<Vec<_>>();
  json!({"style":name,"videos":items.len(),"median_views":median(views).unwrap_or(0.0).max(0.0) as u64,
   "median_engagement_percent":median(engagement).map(|v|python_round(v,2)),"median_average_view_percentage":median(retention).map(|v|python_round(v,2))})
 }).collect::<Vec<_>>();
 style_rows.sort_by(|a,b|num(b,"median_views").total_cmp(&num(a,"median_views")));
 let mut topic_rows=topics.into_iter().filter(|(_,v)|v.len()>=2).map(|(name,items)|{
  let views=items.iter().map(|r|num(r,"views")).collect::<Vec<_>>();
  let engagement=items.iter().map(|r|crate::analytics::engagement(r)).collect::<Vec<_>>();
  let retention=items.iter().filter(|r|r.get("average_view_percentage").is_some_and(|v|!v.is_null())).map(|r|num(r,"average_view_percentage")).collect::<Vec<_>>();
  json!({"topic":name,"videos":items.len(),"median_views":median(views).unwrap_or(0.0).max(0.0) as u64,
   "median_engagement_percent":median(engagement).map(|v|python_round(v,2)),"median_average_view_percentage":median(retention).map(|v|python_round(v,2))})
 }).collect::<Vec<_>>();
 topic_rows.sort_by(|a,b|num(b,"median_views").total_cmp(&num(a,"median_views")));topic_rows.truncate(8);
 let mut hour_rows=hours.into_iter().filter(|(_,v)|v.len()>=2).map(|(hour,views)|json!({"hour":hour,"videos":views.len(),"median_views":median(views).unwrap_or(0.0).max(0.0) as u64})).collect::<Vec<_>>();
 hour_rows.sort_by(|a,b|num(b,"median_views").total_cmp(&num(a,"median_views")));hour_rows.truncate(5);
 let ranked=mature.iter().filter(|r|r.get("views").is_some_and(|v|!v.is_null())).copied().collect::<Vec<_>>();
 let mut best=ranked.clone();best.sort_by(|a,b|crate::analytics::score(b).total_cmp(&crate::analytics::score(a)));let best_count=5.min((ranked.len()/2).max(1));best.truncate(best_count);
 let best_ids=best.iter().filter_map(|r|r["id"].as_i64()).collect::<std::collections::HashSet<_>>();
 let mut low=ranked;low.sort_by(|a,b|crate::analytics::score(a).total_cmp(&crate::analytics::score(b)));low.retain(|r|r["id"].as_i64().map_or(true,|id|!best_ids.contains(&id)));low.truncate(5);
 let examples=|items:Vec<&Value>|items.into_iter().map(|r|json!({"id":r["id"],"title":r["title"],"topic":r["topic"],"style":r["style"],"views":r["views"],"likes":r["likes"],"comments":r["comments"],"average_view_percentage":r["average_view_percentage"],"creative":creative(r,history)})).collect::<Vec<_>>();
 let verdict=match score_views{None=>format!("needs at least 5 scored videos with stats (has {})",scored.len()),Some(v) if v>=0.5=>"the score predicts views well".into(),Some(v) if v>=0.25=>"the score predicts views somewhat".into(),Some(v) if v> -0.1=>"the score does not predict views on this channel yet".into(),_=>"higher scores went with fewer views here: trust your own judgement over the score".into()};
 let creative_notes=creative_insights(&mature.iter().copied().collect::<Vec<_>>(),history,3);
 let prompt_insights=crate::analytics::prompt_insights(&mature,5);
 let with_stats=uploaded.iter().filter(|r|r.get("views").is_some_and(|v|!v.is_null())).count();
 let with_retention=uploaded.iter().filter(|r|r.get("views").is_some_and(|v|!v.is_null())&&r.get("average_view_percentage").is_some_and(|v|!v.is_null())).count();
 let updated_at=chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs,false);
 let mut note_lines=vec![
  format!("Last refreshed: {updated_at}"),
  format!("Channel evidence: {} uploaded videos tracked; {} have view counts; {} have average-view percentage; {} videos have mature (48+ hour) stats.",uploaded.len(),with_stats,with_retention,mature.len())
 ];
 if !prompt_insights.is_empty(){note_lines.push(prompt_insights.clone());}
 else if with_stats<3{note_lines.push("Early-learning stage: not enough mature performance data yet. Keep topics varied and gather more uploads; do not overfit to one video's views.".into());}
 else{note_lines.push("Performance comparisons are available, but there are not yet enough mature videos for reliable pattern notes. Treat early signals as tentative.".into());}
 if !creative_notes.is_empty(){note_lines.push(creative_notes.clone());}
 else{note_lines.push("Creative-pattern learning is waiting for at least three mature videos with saved scripts and performance data.".into());}
 let mut style_signal=style_rows.clone();style_signal.sort_by(|a,b|num(b,"median_views").total_cmp(&num(a,"median_views")));
 if !style_signal.is_empty(){note_lines.push(format!("Format signal (median views, descriptive only): {}",style_signal.iter().take(4).map(|row|format!("{} ({} videos, median {} views)",row["style"].as_str().unwrap_or("unknown"),row["videos"].as_u64().unwrap_or(0),comma_count(num(row,"median_views").round().max(0.0) as u64))).collect::<Vec<_>>().join("; ")));}
 if !topic_rows.is_empty(){note_lines.push(format!("Repeated-topic signal: {}",topic_rows.iter().take(4).map(|row|format!("{} ({} videos, median {} views)",row["topic"].as_str().unwrap_or("unknown"),row["videos"].as_u64().unwrap_or(0),comma_count(num(row,"median_views").round().max(0.0) as u64))).collect::<Vec<_>>().join("; ")));}
 note_lines.push("Next-video rules: choose a fresh topic automatically from configured niches/topic sources; avoid recent titles and duplicate angles; use repeated performance patterns as hypotheses, not guarantees; never sacrifice factual accuracy or story clarity for views. Use visual examples as relevance guidance, not a requirement to copy their asset mix or editing.".into());
 let notes=note_lines.join("\n\n");
 let calibration=json!({"videos":mature.len(),"scored":scored.len(),"retention_scored":retention.len(),"timezone":if timezone.is_empty(){"server local time"}else{timezone},
  "score_vs_views":score_views,"score_vs_retention":score_retention,"verdict":verdict.clone(),"styles":style_rows.clone(),"topics":topic_rows.clone(),"hours":hour_rows.clone()});
 let payload=json!({"updated_at":updated_at,"stats_updated":stats_updated,"tracked_videos":uploaded.len(),
  "mature_videos":mature.len(),"videos_with_stats":with_stats,"videos_with_retention":with_retention,
  "score_vs_views":score_views,"score_vs_retention":score_retention,"verdict":verdict,"styles":style_rows,"topics":topic_rows,
  "hours":hour_rows,"calibration":calibration,"higher_performers":examples(best),"lower_performers":examples(low),"creative_notes":creative_notes,"prompt_insights":prompt_insights,"notes":notes});
 let serialized=payload.to_string();
 let _=history.set_meta(META_KEY,Some(&serialized));
 let _=history.set_meta(PYTHON_META_KEY,Some(&serialized));payload
}
pub fn read(history:&History)->Value{
 let report=history.get_meta(META_KEY).ok().flatten().filter(|value|!value.trim().is_empty()&&value.trim()!="{}")
  .or_else(||history.get_meta(PYTHON_META_KEY).ok().flatten().filter(|value|!value.trim().is_empty()))
  .and_then(|v|serde_json::from_str::<Value>(&v).ok()).unwrap_or_else(||json!({}));
 let manual=history.get_meta(NOTES_KEY).ok().flatten().filter(|value|!value.trim().is_empty())
  .or_else(||history.get_meta(PYTHON_NOTES_KEY).ok().flatten().filter(|value|!value.trim().is_empty())).unwrap_or_default();
 let mut evidence=report.get("notes").and_then(Value::as_str).unwrap_or("").to_owned();
 if let Some(insights)=report.get("prompt_insights").and_then(Value::as_str).filter(|v|!v.is_empty()){
  if !evidence.contains(insights){evidence.push_str("\n\n");evidence.push_str(insights);}
 }
 if let Some(styles)=report.get("styles").and_then(Value::as_array){
  let rows=styles.iter().filter_map(|v|Some(format!("{}: {} mature videos, median {} views",v["style"].as_str()?,v["videos"].as_u64().unwrap_or(0),v["median_views"].as_f64().unwrap_or(0.0).round() as u64))).collect::<Vec<_>>();
  if !rows.is_empty()&&!evidence.contains("Format signal (median views"){evidence.push_str("\nFormat evidence: ");evidence.push_str(&rows.join("; "));}
 }
 if let Some(topics)=report.get("topics").and_then(Value::as_array){
  let rows=topics.iter().filter_map(|v|Some(format!("{} ({} videos, median {} views)",v["topic"].as_str()?,v["videos"].as_u64().unwrap_or(0),v["median_views"].as_f64().unwrap_or(0.0).round() as u64))).collect::<Vec<_>>();
  if !rows.is_empty()&&!evidence.contains("Repeated-topic signal:"){evidence.push_str("\nRepeated topic evidence: ");evidence.push_str(&rows.join("; "));}
 }
 for (label,key) in [("Higher performers","higher_performers"),("Lower performers","lower_performers")]{
  if let Some(items)=report.get(key).and_then(Value::as_array){
   if !items.is_empty(){evidence.push_str(&format!("\n{label} (examples, not templates):"));
    for item in items.iter().take(5){
     evidence.push_str(&format!("\n- {} | topic {} | format {} | {} views | retention {}% | opening: {} | ending: {}",
      item["title"].as_str().unwrap_or("untitled"),item["topic"].as_str().unwrap_or("unknown"),item["style"].as_str().unwrap_or("unknown"),
      item["views"].as_u64().unwrap_or(0),item["average_view_percentage"].as_f64().map(|v|format!("{v:.1}")).unwrap_or_else(||"unavailable".into()),
      item.pointer("/creative/hook").and_then(Value::as_str).unwrap_or("unavailable"),
      item.pointer("/creative/ending").and_then(Value::as_str).unwrap_or("unavailable")));
     for (label,key) in [("visual queries","visual_queries"),("visual prompts","visual_prompts")]{
      if let Some(values)=item.pointer(&format!("/creative/{key}")).and_then(Value::as_array){
       let snippets=values.iter().filter_map(Value::as_str).take(4).collect::<Vec<_>>();
       if !snippets.is_empty(){evidence.push_str(&format!("\n  {label}: {}",snippets.join("; ")));}
      }
     }
    }
   }
  }
 }
 let prompt_notes=[evidence.trim(),manual.trim()].into_iter().filter(|v|!v.is_empty()).collect::<Vec<_>>().join("\n\n");
 json!({"report":report,"notes":report.get("notes").and_then(Value::as_str).unwrap_or(""),
  "manual_notes":manual,"prompt_notes":prompt_notes})
}
pub fn save_manual(history:&History,notes:&str)->anyhow::Result<Value>{
 let value=notes.trim().chars().take(5000).collect::<String>();
 history.set_meta(NOTES_KEY,Some(&value))?;
 history.set_meta(PYTHON_NOTES_KEY,Some(&value))?;Ok(read(history))
}

#[cfg(test)]mod tests{
 use super::*;
 #[test]fn maturity_prefers_publish_at_over_uploaded_at_like_python_sql_coalesce(){
  let now=chrono::Utc::now();let old=(now-chrono::Duration::hours(72)).to_rfc3339();let recent=(now-chrono::Duration::hours(24)).to_rfc3339();
  assert!(is_mature(&json!({"publish_at":old,"uploaded_at":recent}),&now));
  assert!(is_mature(&json!({"publish_at":null,"uploaded_at":old}),&now));
  let future=(now+chrono::Duration::hours(2)).to_rfc3339();
  assert!(!is_mature(&json!({"publish_at":future,"uploaded_at":old}),&now));
 }
 #[test]fn spearman_detects_monotonic_order(){assert_eq!(spearman(&[1.0,2.0,3.0],&[10.0,20.0,30.0]),Some(1.0));}
 #[test]fn median_handles_even_and_odd(){assert_eq!(median(vec![1.0,3.0]),Some(2.0));assert_eq!(median(vec![1.0,2.0,3.0]),Some(2.0));}
 #[test]fn reads_and_writes_python_learning_metadata_keys(){
  let path=std::env::temp_dir().join(format!("purffle-learning-compat-{}.db",std::process::id()));
  let history=History::open(&path).unwrap();
  history.set_meta(META_KEY,Some("{}")).unwrap();history.set_meta(NOTES_KEY,Some("")).unwrap();
  history.set_meta(PYTHON_META_KEY,Some(r#"{"notes":"older creator evidence"}"#)).unwrap();
  history.set_meta(PYTHON_NOTES_KEY,Some("manual creator preference")).unwrap();
  let loaded=read(&history);
  assert!(loaded["prompt_notes"].as_str().unwrap().contains("older creator evidence"));
  assert!(loaded["prompt_notes"].as_str().unwrap().contains("manual creator preference"));
  save_manual(&history,"updated manual note").unwrap();
  assert_eq!(history.get_meta(PYTHON_NOTES_KEY).unwrap().as_deref(),Some("updated manual note"));
  drop(history);let _=std::fs::remove_file(&path);let _=std::fs::remove_file(path.with_extension("db-wal"));let _=std::fs::remove_file(path.with_extension("db-shm"));
 }
 #[test]fn creative_learning_reads_python_folder_artifacts(){
  let root=std::env::temp_dir().join(format!("purffle-creative-evidence-{}",std::process::id()));
  std::fs::create_dir_all(&root).unwrap();
  std::fs::write(root.join("script.json"),r#"{"scenes":[{"narration":"A surprising opening","search_query":"octopus camouflage","image_prompt":"octopus changing colour"}]}"#).unwrap();
  std::fs::write(root.join("metadata.json"),r#"{"visual_coverage_percent":92,"visual_sources":["commons","pexels"]}"#).unwrap();
  let db=root.join("history.db");let history=History::open(&db).unwrap();
  let row=json!({"id":77,"folder":root.to_string_lossy()});
  let item=creative(&row,&history);
  assert_eq!(item["hook"],"A surprising opening");
  assert_eq!(item["visual_coverage"],92);
  assert_eq!(item["visual_sources"],json!(["commons","pexels"]));
  drop(history);let _=std::fs::remove_dir_all(root);
 }
}
