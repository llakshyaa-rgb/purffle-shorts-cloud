//! Channel-performance analysis over durable video history.
//! Public engagement and average-view metrics are explicitly treated as proxies, not full retention curves.
use serde_json::{json,Value};
use std::collections::BTreeMap;

fn n(v:&Value,k:&str)->f64{v.get(k).and_then(Value::as_f64).or_else(||v.get(k).and_then(Value::as_i64).map(|x|x as f64)).unwrap_or(0.0)}
fn s(v:&Value,k:&str)->String{v.get(k).and_then(Value::as_str).unwrap_or("").to_owned()}
fn log_views(row:&Value)->f64{n(row,"views").max(0.0).ln_1p()}
fn engagement(row:&Value)->f64{
 let views=n(row,"views").max(0.0);if views<=0.0{return 0.0;}
 (4.0*n(row,"likes").max(0.0)/views).min(0.8)+(8.0*n(row,"comments").max(0.0)/views).min(0.4)
}
/// Python-compatible ranking signal: log reach is primary; capped engagement and retention are tie-breakers.
pub fn score(row:&Value)->f64{
 let retention=row.get("average_view_percentage").and_then(Value::as_f64);
 log_views(row)+engagement(row)+retention.map(|v|(v.clamp(0.0,110.0)-50.0)/100.0).unwrap_or(0.0)
}
fn mature(row:&Value,now:&chrono::DateTime<chrono::Utc>)->bool{
 row.get("uploaded_at").or_else(||row.get("created_at")).and_then(Value::as_str)
  .and_then(|v|chrono::DateTime::parse_from_rfc3339(v).ok())
  .is_some_and(|v|now.signed_duration_since(v.with_timezone(&chrono::Utc)).num_hours()>=48)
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
 if sx==0.0||sy==0.0{None}else{Some((cov/(sx*sy)*1000.0).round()/1000.0)}
}
fn ranked_row(row:&Value)->Value{let mut v=row.clone();if let Some(o)=v.as_object_mut(){o.insert("performance_score".into(),json!(score(row)));}v}
/// Complete channel summary. Reach totals include all uploads; comparative rankings use mature uploads only.
pub fn report(rows:&[Value])->Value{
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
 let best_ids=best.iter().take(5).filter_map(|r|r["id"].as_i64()).collect::<std::collections::HashSet<_>>();
 let low=worst.iter().filter(|r|r["id"].as_i64().map_or(true,|id|!best_ids.contains(&id))).take(3).cloned().collect::<Vec<_>>();
 best.truncate(5);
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
  "repeated_topics":topic_rows,"top_videos":best,"lower_performers":low,
  "note":"Reach, capped engagement and optional average-view percentage are comparative proxies. Only videos at least 48 hours old are used for rankings; public metrics are not second-by-second audience retention."})
}

#[cfg(test)]
mod tests{
 use super::*;
 #[test]fn score_prioritizes_log_reach_and_caps_engagement(){
  let a=json!({"views":1000,"likes":100,"comments":10,"average_view_percentage":70.0});
  let b=json!({"views":100,"likes":100,"comments":10,"average_view_percentage":70.0});
  assert!(score(&a)>score(&b));
 }
 #[test]fn report_keeps_upload_totals_even_without_mature_rows(){
  let rows=vec![json!({"youtube_id":"abc","views":20,"likes":2,"comments":1,"created_at":chrono::Utc::now().to_rfc3339()})];
  let result=report(&rows);assert_eq!(result["uploaded"],1);assert_eq!(result["mature_videos"],0);
 }
}
