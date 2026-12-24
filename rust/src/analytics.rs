//! Channel-performance analysis over durable video history.
//! Public engagement and average-view metrics are explicitly treated as proxies, not full retention curves.
use serde_json::{json,Value};
use chrono::Timelike;
use std::collections::BTreeMap;
use crate::history::History;
use std::time::{SystemTime,UNIX_EPOCH};

fn n(v:&Value,k:&str)->f64{v.get(k).and_then(Value::as_f64).or_else(||v.get(k).and_then(Value::as_i64).map(|x|x as f64)).unwrap_or(0.0)}
fn s(v:&Value,k:&str)->String{v.get(k).and_then(Value::as_str).unwrap_or("").to_owned()}
fn log_views(row:&Value)->f64{n(row,"views").max(0.0).ln_1p()}
pub(crate) fn engagement(row:&Value)->f64{
 let views=n(row,"views").max(0.0);if views<=0.0{return 0.0;}
 (4.0*n(row,"likes").max(0.0)/views).min(0.8)+(8.0*n(row,"comments").max(0.0)/views).min(0.4)
}
/// Python-compatible ranking signal: log reach is primary; capped engagement and retention are tie-breakers.
pub fn score(row:&Value)->f64{
 let retention=row.get("average_view_percentage").and_then(Value::as_f64);
 log_views(row)+engagement(row)+retention.map(|v|(v.clamp(0.0,110.0)-50.0)/100.0).unwrap_or(0.0)
}
const MIN_STYLE_RESULTS:usize=8;
fn uniform(seed:&mut u64)->f64{
 if *seed==0{*seed=0x9E3779B97F4A7C15;}
 *seed^=*seed<<13;*seed^=*seed>>7;*seed^=*seed<<17;
 (((*seed>>11) as f64)+0.5)/((1u64<<53) as f64)
}
fn gaussian(seed:&mut u64)->f64{
 let u1=uniform(seed).max(f64::MIN_POSITIVE);let u2=uniform(seed);
 (-2.0*u1.ln()).sqrt()*(std::f64::consts::TAU*u2).cos()
}
/// Match Python analytics.choose_style: sample standard deviation with a 0.35 floor.
fn prior_standard_deviation(values:&[f64])->f64{
 if values.is_empty(){return 0.35;}
 let mean=values.iter().sum::<f64>()/values.len() as f64;
 let denominator=values.len().saturating_sub(1).max(1) as f64;
 (values.iter().map(|value|(value-mean).powi(2)).sum::<f64>()/denominator).sqrt().max(0.35)
}
/// Thompson-sample the next creative style from mature channel results.
pub fn choose_style_with_seed(history:&History,candidates:&[String],seed:u64)->Option<String>{
 if candidates.is_empty(){return None;}
 let rows=history.results(48).ok()?.into_iter().filter(|row|row.get("style").and_then(Value::as_str).is_some_and(|v|!v.is_empty())).collect::<Vec<_>>();
 if rows.len()<MIN_STYLE_RESULTS{return None;}
 let values=rows.iter().map(score).collect::<Vec<_>>();
 let mean0=values.iter().sum::<f64>()/values.len() as f64;
 let sd0=prior_standard_deviation(&values);let mut random=seed;
 let mut best:Option<String>=None;let mut best_draw=f64::NEG_INFINITY;
 for style in candidates{
  let samples=rows.iter().filter(|row|row.get("style").and_then(Value::as_str)==Some(style.as_str())).map(score).collect::<Vec<_>>();
  let n=samples.len() as f64;let mean=(2.0*mean0+samples.iter().sum::<f64>())/(2.0+n);
  let draw=mean+(sd0/(2.0+n).sqrt())*gaussian(&mut random);
  if draw>best_draw{best=Some(style.clone());best_draw=draw;}
 }
 best
}
pub fn choose_style(history:&History,candidates:&[String])->Option<String>{
 let seed=SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos() as u64
  ^(std::process::id() as u64).rotate_left(23);
 choose_style_with_seed(history,candidates,seed)
}
fn mature(row:&Value,now:&chrono::DateTime<chrono::Utc>)->bool{
 row.get("views").is_some_and(|value|!value.is_null())
  &&row.get("parent_id").is_none_or(Value::is_null)
  &&row.get("publish_at").filter(|v|!v.is_null()).or_else(||row.get("uploaded_at")).and_then(Value::as_str)
   .and_then(|v|chrono::DateTime::parse_from_rfc3339(v).ok())
   .is_some_and(|v|now.signed_duration_since(v.with_timezone(&chrono::Utc)).num_hours()>=48)
}
fn format_count(value:f64)->String{
 let mut digits=(value.max(0.0).trunc() as u64).to_string();let mut i=digits.len() as isize-3;
 while i>0{digits.insert(i as usize,',');i-=3;}digits
}
/// Prompt guidance from the ten most recently uploaded mature videos, matching Python analytics.insights.
pub fn prompt_insights(rows:&[&Value],limit:usize)->String{
 let mut recent=rows.iter().copied().filter(|r|r.get("views").is_some_and(|v|!v.is_null())).collect::<Vec<_>>();
 recent.sort_by(|a,b|b.get("id").and_then(Value::as_i64).cmp(&a.get("id").and_then(Value::as_i64)));
 recent.truncate(10);
 if recent.len()<3{return String::new();}
 let mut ranked=recent.clone();ranked.sort_by(|a,b|score(b).total_cmp(&score(a)));
 let best=ranked.iter().take(limit).copied().collect::<Vec<_>>();
 let best_ids=best.iter().filter_map(|r|r.get("id").and_then(Value::as_i64)).collect::<std::collections::HashSet<_>>();
 let worst=ranked.iter().rev().filter(|r|r.get("id").and_then(Value::as_i64).map_or(true,|id|!best_ids.contains(&id))).take(3).copied().collect::<Vec<_>>();
 let describe=|row:&&Value|{
  let views=n(row,"views").max(0.0);let likes=n(row,"likes").max(0.0);let comments=n(row,"comments").max(0.0);
  let rate=if views>0.0{100.0*(likes+comments)/views}else{0.0};
  let topic=row.get("topic").and_then(Value::as_str).filter(|v|!v.trim().is_empty())
   .or_else(||row.get("subject").and_then(Value::as_str).filter(|v|!v.trim().is_empty())).unwrap_or("topic not recorded");
  let style=row.get("style").and_then(Value::as_str).filter(|v|!v.is_empty()).unwrap_or("?");
  let title=row.get("title").and_then(Value::as_str).unwrap_or("Untitled");
  let retention=match (row.get("average_view_percentage").and_then(Value::as_f64),row.get("average_view_duration").and_then(Value::as_f64)){
   (Some(p),Some(d))=>format!(" | avg viewed: {p:.1}% | avg view duration: {d:.1}s"),
   _=>" | avg-view metrics unavailable".into()
  };
  format!("- \"{}\" | topic: {} | format: {} | {} views | {} likes | {} comments | {:.2}% likes+comments per view{}",
   title,topic.chars().take(100).collect::<String>(),style,format_count(views),format_count(likes),format_count(comments),rate,retention)
 };
 let mut out=vec!["Channel evidence (videos at least 48 hours old; rank combines log views, capped engagement, and average-view percentage when available; public view/like/comment proxies alone are not true audience retention):".to_owned(),
  "Videos that performed best by the available performance signal:".to_owned()];
 out.extend(best.iter().map(describe));
 if !worst.is_empty(){out.push("Lower performers:".into());out.extend(worst.iter().map(describe));}
 let mut topics:BTreeMap<String,Vec<f64>>=BTreeMap::new();
 for row in &recent{
  let topic=row.get("topic").and_then(Value::as_str).filter(|v|!v.trim().is_empty())
   .or_else(||row.get("subject").and_then(Value::as_str).filter(|v|!v.trim().is_empty())).unwrap_or("").trim();
  if !topic.is_empty(){topics.entry(topic.to_lowercase()).or_default().push(score(row));}
 }
 let mut repeated=topics.into_iter().filter(|(_,v)|v.len()>=2).map(|(name,v)|(name,v.len(),v.iter().sum::<f64>()/v.len() as f64)).collect::<Vec<_>>();
 repeated.sort_by(|a,b|b.2.total_cmp(&a.2).then_with(||b.1.cmp(&a.1)));repeated.truncate(3);
 if !repeated.is_empty(){out.push(format!("Topics with repeated evidence (at least 2 mature videos): {}",repeated.iter().map(|(name,count,_)|format!("{name} ({count} videos)")).collect::<Vec<_>>().join("; ")));}
 out.push("Use these as weak guidance, not guarantees. Prefer patterns repeated across videos, preserve topic accuracy and novelty, and do not copy winning titles or infer causation from one upload.".into());
 out.join("\n")
}

fn ranks(values:&[f64])->Vec<f64>{
 let mut order=(0..values.len()).collect::<Vec<_>>();order.sort_by(|a,b|values[*a].total_cmp(&values[*b]));
 let mut result=vec![0.0;values.len()];let mut i=0;
 while i<order.len(){let mut j=i;while j+1<order.len()&&values[order[j+1]]==values[order[i]]{j+=1;}
  let rank=(i+j) as f64/2.0+1.0;for k in i..=j{result[order[k]]=rank;}i=j+1;
 }result
}
fn spearman(x:&[f64],y:&[f64])->Option<f64>{
 if x.len()!=y.len()||x.len()<3{return None;}let a=ranks(x);let b=ranks(y);let n=a.len() as f64;
 let ma=a.iter().sum::<f64>()/n;let mb=b.iter().sum::<f64>()/n;
 let cov=a.iter().zip(&b).map(|(x,y)|(x-ma)*(y-mb)).sum::<f64>();
 let sx=a.iter().map(|v|(v-ma).powi(2)).sum::<f64>().sqrt();let sy=b.iter().map(|v|(v-mb).powi(2)).sum::<f64>().sqrt();
 if sx==0.0||sy==0.0{None}else{Some(python_round(cov/(sx*sy),3))}
}
fn ranked_row(row:&Value)->Value{let mut v=row.clone();if let Some(o)=v.as_object_mut(){o.insert("performance_score".into(),json!(score(row)));}v}

fn python_round(value:f64,places:u32)->f64{
 let factor=10_f64.powi(places as i32);let scaled=value*factor;let floor=scaled.floor();let fraction=scaled-floor;
 let rounded=if fraction<0.5{floor}else if fraction>0.5{floor+1.0}else if (floor as i64)%2==0{floor}else{floor+1.0};rounded/factor
}
fn median(values:&mut [f64])->Option<f64>{
 if values.is_empty(){return None;}
 values.sort_by(f64::total_cmp);let n=values.len();
 Some(if n%2==1{values[n/2]}else{(values[n/2-1]+values[n/2])/2.0})
}
fn local_hour(row:&Value,timezone:&str)->Option<u32>{
 let raw=row.get("publish_at").or_else(||row.get("uploaded_at")).and_then(Value::as_str)?;
 let parsed=chrono::DateTime::parse_from_rfc3339(raw).ok()?.with_timezone(&chrono::Utc);
 if let Ok(tz)=timezone.parse::<chrono_tz::Tz>(){Some(parsed.with_timezone(&tz).hour())}
 else{Some(parsed.with_timezone(&chrono::Local).hour())}
}
pub(crate) fn calibration(rows:&[Value],timezone:&str)->Value{
 let now=chrono::Utc::now();
 let eligible=rows.iter().filter(|r|mature(r,&now)).collect::<Vec<_>>();
 let scored=eligible.iter().copied().filter(|r|!r["score"].is_null()&&!r["views"].is_null()).collect::<Vec<_>>();
 let retained=scored.iter().copied().filter(|r|!r["average_view_percentage"].is_null()).collect::<Vec<_>>();
 let score_views=if scored.len()>=5{spearman(&scored.iter().map(|r|n(r,"score")).collect::<Vec<_>>(),&scored.iter().map(|r|n(r,"views")).collect::<Vec<_>>())}else{None};
 let score_retention=if retained.len()>=5{spearman(&retained.iter().map(|r|n(r,"score")).collect::<Vec<_>>(),&retained.iter().map(|r|n(r,"average_view_percentage")).collect::<Vec<_>>())}else{None};
 let mut styles:BTreeMap<String,Vec<&Value>>=BTreeMap::new();
 let mut topics:BTreeMap<String,Vec<&Value>>=BTreeMap::new();
 let mut hours:BTreeMap<u32,Vec<f64>>=BTreeMap::new();
 for row in &eligible{
  styles.entry(if s(row,"style").is_empty(){"other".into()}else{s(row,"style")}).or_default().push(row);
  let topic=s(row,"topic");let topic=if topic.trim().is_empty(){s(row,"subject")}else{topic};
  if !topic.trim().is_empty(){topics.entry(topic.to_lowercase()).or_default().push(row);}
  if let Some(hour)=local_hour(row,timezone){hours.entry(hour).or_default().push(n(row,"views"));}
 }
 let mut style_rows=styles.into_iter().map(|(style,items)|{
  let mut views=items.iter().map(|r|n(r,"views")).collect::<Vec<_>>();
  let mut engagement=items.iter().filter_map(|r|{
   let v=n(r,"views");if v<=0.0{None}else{Some(100.0*(n(r,"likes")+n(r,"comments"))/v)}
  }).collect::<Vec<_>>();
  let mut retention=items.iter().filter(|r|!r["average_view_percentage"].is_null()).map(|r|n(r,"average_view_percentage")).collect::<Vec<_>>();
  json!({"style":style,"videos":items.len(),"median_views":median(&mut views).unwrap_or(0.0) as u64,
   "median_engagement_percent":median(&mut engagement).map(|v|python_round(v,2)),"median_average_view_percentage":median(&mut retention).map(|v|python_round(v,2))})
 }).collect::<Vec<_>>();
 let mut topic_rows=topics.into_iter().filter(|(_,items)|items.len()>=2).map(|(topic,items)|{
  let mut views=items.iter().map(|r|n(r,"views")).collect::<Vec<_>>();
  let mut engagement=items.iter().filter_map(|r|{let v=n(r,"views");if v>0.0{Some(100.0*(n(r,"likes")+n(r,"comments"))/v)}else{None}}).collect::<Vec<_>>();
  let mut retention=items.iter().filter(|r|!r["average_view_percentage"].is_null()).map(|r|n(r,"average_view_percentage")).collect::<Vec<_>>();
  json!({"topic":topic,"videos":items.len(),"median_views":median(&mut views).unwrap_or(0.0) as u64,
   "median_engagement_percent":median(&mut engagement),"median_average_view_percentage":median(&mut retention)})
 }).collect::<Vec<_>>();
 style_rows.sort_by(|a,b|b["median_views"].as_u64().unwrap_or(0).cmp(&a["median_views"].as_u64().unwrap_or(0)));
 topic_rows.sort_by(|a,b|b["median_views"].as_u64().unwrap_or(0).cmp(&a["median_views"].as_u64().unwrap_or(0))
  .then_with(||b["videos"].as_u64().unwrap_or(0).cmp(&a["videos"].as_u64().unwrap_or(0))));
 topic_rows.truncate(8);
 let mut hour_rows=hours.into_iter().filter_map(|(hour,mut values)|{
  if values.len()<2{return None;}let count=values.len();Some(json!({"hour":hour,"videos":count,"median_views":median(&mut values).unwrap_or(0.0) as u64}))
 }).collect::<Vec<_>>();
 hour_rows.sort_by(|a,b|b["median_views"].as_u64().unwrap_or(0).cmp(&a["median_views"].as_u64().unwrap_or(0)));
 hour_rows.truncate(5);
 let verdict=match score_views{
  None=>format!("needs at least 5 scored videos with stats (has {})",scored.len()),
  Some(v) if v>=0.5=>"the score predicts views well".into(),
  Some(v) if v>=0.25=>"the score predicts views somewhat".into(),
  Some(v) if v> -0.1=>"the score does not predict views on this channel yet".into(),
  Some(_)=>"higher scores went with fewer views here: trust your own judgement over the score".into()
 };
 json!({"videos":eligible.len(),"scored":scored.len(),"retention_scored":retained.len(),
  "timezone":if timezone.is_empty(){"server local time"}else{timezone},"score_vs_views":score_views,
  "score_vs_retention":score_retention,"verdict":verdict,"styles":style_rows,"topics":topic_rows,"hours":hour_rows})
}

/// Complete channel summary. Reach totals include all uploads; comparative rankings use mature uploads only.
pub fn report(rows:&[Value])->Value{ report_with_timezone(rows, "") }
pub fn report_with_timezone(rows:&[Value],timezone:&str)->Value{
 let uploaded=rows.iter().filter(|r|!s(r,"youtube_id").is_empty()).collect::<Vec<_>>();
 let now=chrono::Utc::now();let mature=uploaded.iter().filter(|r|mature(r,&now)).copied().collect::<Vec<_>>();
 let mut styles:BTreeMap<String,Vec<&Value>>=BTreeMap::new();
 let mut topics:BTreeMap<String,Vec<&Value>>=BTreeMap::new();
 for r in &mature{
  styles.entry(if s(r,"style").is_empty(){"auto".into()}else{s(r,"style")}).or_default().push(r);
  let topic=s(r,"topic");if !topic.trim().is_empty(){topics.entry(topic.to_lowercase()).or_default().push(r);}
 }
 let mut style_rows=styles.into_iter().map(|(style,items)|{
  let count=items.len();let avg_score=items.iter().map(|r|score(r)).sum::<f64>()/count.max(1) as f64;
  let avg_views=items.iter().map(|r|n(r,"views")).sum::<f64>()/count.max(1) as f64;
  let avg_retention=items.iter().filter(|r|r.get("average_view_percentage").is_some_and(|v|!v.is_null())).map(|r|n(r,"average_view_percentage")).collect::<Vec<_>>();
  json!({"style":style,"videos":count,"average_score":avg_score,"average_views":avg_views,
   "average_view_percentage":if avg_retention.is_empty(){Value::Null}else{json!(avg_retention.iter().sum::<f64>()/avg_retention.len() as f64)}})
 }).collect::<Vec<_>>();
 style_rows.sort_by(|a,b|b["average_score"].as_f64().unwrap_or(0.0).total_cmp(&a["average_score"].as_f64().unwrap_or(0.0)));
 let mut topic_rows=topics.into_iter().filter(|(_,v)|v.len()>=2).map(|(topic,items)|{
  let mut scores=items.iter().map(|r|score(r)).collect::<Vec<_>>();scores.sort_by(f64::total_cmp);
  let median=if scores.len()%2==1{scores[scores.len()/2]}else{(scores[scores.len()/2-1]+scores[scores.len()/2])/2.0};
  let mut views=items.iter().map(|r|n(r,"views")).collect::<Vec<_>>();views.sort_by(f64::total_cmp);
  let median_views=if views.len()%2==1{views[views.len()/2]}else{(views[views.len()/2-1]+views[views.len()/2])/2.0};
  json!({"topic":topic,"videos":items.len(),"median_performance_signal":median,"median_views":median_views})
 }).collect::<Vec<_>>();
 topic_rows.sort_by(|a,b|b["median_performance_signal"].as_f64().unwrap_or(0.0).total_cmp(&a["median_performance_signal"].as_f64().unwrap_or(0.0)));
 topic_rows.truncate(10);
 let mut best=mature.iter().filter(|r|r.get("views").is_some_and(|v|!v.is_null())).map(|r|ranked_row(r)).collect::<Vec<_>>();
 best.sort_by(|a,b|b["performance_score"].as_f64().unwrap_or(0.0).total_cmp(&a["performance_score"].as_f64().unwrap_or(0.0)));
 let mut worst=best.clone();worst.sort_by(|a,b|a["performance_score"].as_f64().unwrap_or(0.0).total_cmp(&b["performance_score"].as_f64().unwrap_or(0.0)));
 let best_count=5.min((best.len()/2).max(1));
 let best_ids=best.iter().take(best_count).filter_map(|r|r["id"].as_i64()).collect::<std::collections::HashSet<_>>();
 let low=worst.iter().filter(|r|r["id"].as_i64().map_or(true,|id|!best_ids.contains(&id))).take(5).cloned().collect::<Vec<_>>();
 best.truncate(best_count);
 let views=uploaded.iter().map(|r|n(r,"views")).sum::<f64>();
 let likes=uploaded.iter().map(|r|n(r,"likes")).sum::<f64>();
 let comments=uploaded.iter().map(|r|n(r,"comments")).sum::<f64>();
 let with_stats=mature.iter().filter(|r|r.get("views").is_some_and(|v|!v.is_null())).collect::<Vec<_>>();
 let with_retention=with_stats.iter().filter(|r|r.get("average_view_percentage").is_some_and(|v|!v.is_null())).collect::<Vec<_>>();
 let correlation=spearman(&with_stats.iter().map(|r|n(r,"score")).collect::<Vec<_>>(),&with_stats.iter().map(|r|n(r,"views")).collect::<Vec<_>>());
 let retention_correlation=spearman(&with_retention.iter().map(|r|n(r,"score")).collect::<Vec<_>>(),&with_retention.iter().map(|r|n(r,"average_view_percentage")).collect::<Vec<_>>());
 json!({"uploaded":uploaded.len(),"mature_videos":mature.len(),"videos_with_stats":with_stats.len(),
  "videos_with_retention":with_retention.len(),"total_views":views as u64,"total_likes":likes as u64,
  "total_comments":comments as u64,"average_views":if uploaded.is_empty(){0.0}else{views/uploaded.len() as f64},
  "score_vs_views":correlation,"score_vs_retention":retention_correlation,"styles":style_rows,
  "repeated_topics":topic_rows,"top_videos":best,"lower_performers":low,"calibration":calibration(rows,timezone),
  "note":"Reach, capped engagement and optional average-view percentage are comparative proxies. Only videos at least 48 hours old are used for rankings; public metrics are not second-by-second audience retention."})
}

#[cfg(test)]
mod tests{
 use super::*;
 #[test]fn python_round_uses_ties_to_even(){
  assert_eq!(python_round(2.5,0),2.0);assert_eq!(python_round(3.5,0),4.0);assert_eq!(python_round(-2.5,0),-2.0);
 }
 #[test]fn prompt_insights_uses_recent_ten_and_reports_best_worst_and_repeated_topics(){
  let rows=vec![
   json!({"id":1,"title":"v1","topic":"space","style":"hybrid","views":10,"likes":0,"comments":0}),
   json!({"id":2,"title":"v2","topic":"space","style":"hybrid","views":100,"likes":2,"comments":1}),
   json!({"id":3,"title":"v3","topic":"brain","style":"story","views":1000,"likes":20,"comments":3,"average_view_percentage":62.0,"average_view_duration":18.0}),
   json!({"id":4,"title":"v4","topic":"brain","style":"hybrid","views":10000,"likes":100,"comments":10,"average_view_percentage":80.0,"average_view_duration":24.0})
  ];
  let refs=rows.iter().collect::<Vec<_>>();
  let text=prompt_insights(&refs,1);
  assert!(text.contains("v4"));assert!(text.contains("Lower performers"));
  assert!(text.contains("brain (2 videos)"));assert!(text.contains("avg viewed: 80.0%"));
 }
 #[test]fn prompt_insights_waits_for_three_mature_results(){
  let rows=vec![json!({"id":1,"views":10}),json!({"id":2,"views":20})];
  let refs=rows.iter().collect::<Vec<_>>();
  assert!(prompt_insights(&refs,5).is_empty());
 }
 #[test]fn score_prioritizes_log_reach_and_caps_engagement(){
  let a=json!({"views":1000,"likes":100,"comments":10,"average_view_percentage":70.0});
  let b=json!({"views":100,"likes":100,"comments":10,"average_view_percentage":70.0});
  assert!(score(&a)>score(&b));
 }
 #[test]fn calibration_reports_style_topic_and_publish_hour_medians(){
  let rows=vec![
   json!({"score":80,"views":100,"likes":10,"comments":2,"style":"hybrid","topic":"brain","publish_at":"2026-01-01T10:00:00Z","average_view_percentage":70.0}),
   json!({"score":60,"views":300,"likes":12,"comments":3,"style":"hybrid","topic":"brain","publish_at":"2026-01-02T10:00:00Z","average_view_percentage":60.0}),
   json!({"score":50,"views":50,"likes":1,"comments":0,"style":"story","topic":"space","publish_at":"2026-01-03T11:00:00Z"}),
   json!({"score":90,"style":"unpublished-stats","topic":"no views","publish_at":"2026-01-03T11:00:00Z"})
  ];
  let result=calibration(&rows,"UTC");
  assert_eq!(result["videos"],3);
  assert_eq!(result["styles"].as_array().unwrap().len(),2);
  assert_eq!(result["topics"].as_array().unwrap().len(),1);
  assert_eq!(result["hours"].as_array().unwrap().len(),1);
  assert_eq!(result["hours"][0]["hour"],10);
 }
 #[test]fn report_keeps_upload_totals_even_without_mature_rows(){
  let rows=vec![json!({"youtube_id":"abc","views":20,"likes":2,"comments":1,"created_at":chrono::Utc::now().to_rfc3339()})];
  let result=report(&rows);assert_eq!(result["uploaded"],1);assert_eq!(result["mature_videos"],0);
 }
}

#[cfg(test)]
mod style_sampling_tests{
 use super::*;
 #[test]fn prior_deviation_matches_python_sample_stddev_and_floor(){
  assert!((prior_standard_deviation(&[0.0,1.0])-0.5_f64.sqrt()).abs()<1e-12);
  assert_eq!(prior_standard_deviation(&[1.0,1.1]),0.35);
 }
 use serde_json::Map;
 #[test]fn style_sampling_waits_for_eight_mature_original_results(){
  let path=std::env::temp_dir().join(format!("purffle-style-sampling-{}.db",std::process::id()));
  let history=History::open(&path).unwrap();
  let candidates=vec!["story".to_owned(),"facts".to_owned()];
  assert!(choose_style_with_seed(&history,&candidates,42).is_none());
  let uploaded=(chrono::Utc::now()-chrono::Duration::hours(72)).to_rfc3339_opts(chrono::SecondsFormat::Secs,true);
  for index in 0..8{
   let mut fields=Map::new();fields.insert("title".into(),json!(format!("Video {index}")));
   fields.insert("style".into(),json!(if index%2==0{"story"}else{"facts"}));
   fields.insert("views".into(),json!(100+index*25));fields.insert("score".into(),json!(70));
   fields.insert("uploaded_at".into(),json!(uploaded.clone()));fields.insert("youtube_id".into(),json!(format!("video-{index}")));
   history.add_video(&fields).unwrap();
  }
  let first=choose_style_with_seed(&history,&candidates,42).unwrap();
  let second=choose_style_with_seed(&history,&candidates,42).unwrap();
  assert_eq!(first,second);assert!(candidates.contains(&first));
  drop(history);let _=std::fs::remove_file(&path);let _=std::fs::remove_file(path.with_extension("db-wal"));let _=std::fs::remove_file(path.with_extension("db-shm"));
 }
}
