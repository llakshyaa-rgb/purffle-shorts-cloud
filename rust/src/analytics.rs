//! Lightweight channel-performance analysis over the durable video history.
use serde_json::{json, Value};
use std::collections::BTreeMap;

fn n(v:&Value,k:&str)->f64{v.get(k).and_then(Value::as_f64).or_else(||v.get(k).and_then(Value::as_i64).map(|x|x as f64)).unwrap_or(0.0)}
fn s(v:&Value,k:&str)->String{v.get(k).and_then(Value::as_str).unwrap_or("").to_owned()}
/// Engagement score uses normalized public interactions and available retention signals.
/// It is a comparative heuristic, not a prediction of future views.
pub fn score(row:&Value)->f64{
    let views=n(row,"views"); let likes=n(row,"likes"); let comments=n(row,"comments");
    let engagement=if views>0.0{((likes*1.0+comments*2.0)/views*100.0).min(100.0)}else{0.0};
    let retention=n(row,"average_view_percentage").clamp(0.0,200.0);
    let retention_score=if retention>0.0{(retention/100.0*100.0).min(100.0)}else{0.0};
    let has_retention=retention>0.0;
    let mut value=engagement*0.55+if has_retention{retention_score*0.45}else{0.0};
    if views>0.0{value+=((views+1.0).ln()/20.0).clamp(0.0,1.0)*8.0;}
    value.clamp(0.0,100.0)
}
pub fn report(rows:&[Value])->Value{
    let uploaded:Vec<&Value>=rows.iter().filter(|r|!s(r,"youtube_id").is_empty()).collect();
    let mut styles:BTreeMap<String,(usize,f64,f64)>=BTreeMap::new();
    for r in &uploaded{
        let key=if s(r,"style").is_empty(){"auto".into()}else{s(r,"style")};
        let e=styles.entry(key).or_insert((0,0.0,0.0));e.0+=1;e.1+=score(r);e.2+=n(r,"views");
    }
    let mut style_rows:Vec<Value>=styles.into_iter().map(|(style,(count,total,views))|json!({
        "style":style,"videos":count,"average_score":if count>0{total/count as f64}else{0.0},
        "average_views":if count>0{views/count as f64}else{0.0}
    })).collect();
    style_rows.sort_by(|a,b|b["average_score"].as_f64().unwrap_or(0.0).total_cmp(&a["average_score"].as_f64().unwrap_or(0.0)));
    let mut best:Vec<Value>=uploaded.iter().map(|r|{
        let mut item=(*r).clone();
        if let Some(o)=item.as_object_mut(){o.insert("performance_score".into(),json!(score(r)));}
        item
    }).collect();
    best.sort_by(|a,b|b["performance_score"].as_f64().unwrap_or(0.0).total_cmp(&a["performance_score"].as_f64().unwrap_or(0.0)));
    best.truncate(10);
    let views: f64=uploaded.iter().map(|r|n(r,"views")).sum();
    let likes: f64=uploaded.iter().map(|r|n(r,"likes")).sum();
    let comments: f64=uploaded.iter().map(|r|n(r,"comments")).sum();
    json!({"uploaded":uploaded.len(),"total_views":views as u64,"total_likes":likes as u64,
        "total_comments":comments as u64,"average_views":if uploaded.is_empty(){0.0}else{views/uploaded.len() as f64},
        "styles":style_rows,"top_videos":best,
        "note":"Scores are heuristic comparisons from recorded public stats and optional average-view metrics."})
}
