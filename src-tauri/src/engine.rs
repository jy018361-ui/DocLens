//! Closed set of queries. Only bounded integers and static SQL fragments enter SQL.
//! All names, keys, quotes and user values travel as data.
use crate::{audit::Plan, work};
use anyhow::{Result, bail, ensure};
use std::{
    io::Write,
    os::windows::{io::AsRawHandle, process::CommandExt},
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::HANDLE,
    System::{
        ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
        SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX},
    },
};

pub fn free_mb() -> usize {
    let mut m = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    unsafe { GlobalMemoryStatusEx(&mut m) }.map_or(0, |_| (m.ullAvailPhys >> 20) as usize)
}

fn query(p: &Plan) -> Result<String> {
    let q=match p.op.as_str(){
 "repeat"=>{
 let span=if p.hours>0{p.hours as i64*3600}else{(p.days as i64-1)*86400};
 let min=p.min;
 format!("WITH daily AS (SELECT ent,k,ccy,amt,ts,count(*) n FROM src GROUP BY ALL),
 hits AS (SELECT *,sum(n) OVER (PARTITION BY ent,k,ccy,amt ORDER BY ts RANGE BETWEEN {span} PRECEDING AND CURRENT ROW)>={min} AS hit FROM daily),
 members AS (SELECT *,string_agg(strftime(to_timestamp(ts) AT TIME ZONE 'UTC','%Y-%m-%d %H:%M:%S'),' / ' ORDER BY ts) FILTER(hit)
 OVER(PARTITION BY ent,k,ccy,amt ORDER BY ts RANGE BETWEEN CURRENT ROW AND {span} FOLLOWING) AS ends FROM hits)
 SELECT ends,id FROM src JOIN members USING(ent,k,ccy,amt,ts) WHERE ends IS NOT NULL ORDER BY id")
 },
 "duplicates"=>format!("SELECT n,id FROM (SELECT id,count(*) OVER (PARTITION BY ent,k,ccy,amt,x) n FROM src) WHERE n>={} ORDER BY id",p.min),
 "rows"=>"SELECT id FROM src ORDER BY id".into(),
 "group"|"pivot"=>"SELECT ent,k,ccy,x,count(*),sum(amt),string_agg(id::VARCHAR,',' ORDER BY id) FROM src GROUP BY ALL ORDER BY ent,k,ccy,x".into(),
 "aging"=>{
 let ts=crate::audit::timestamp(&p.as_of,false)?;
 format!("SELECT age,CASE WHEN age<0 THEN '未到期' WHEN age<=30 THEN '0–30' WHEN age<=90 THEN '31–90' WHEN age<=365 THEN '91–365' ELSE '超过365' END,id FROM (SELECT id,({ts}-ts)//86400 AS age FROM src) ORDER BY id")
 },
 "reconcile"=> "WITH sums AS (SELECT ent,k,ccy,sum(amt) FILTER(side=1) a,sum(amt) FILTER(side=2) b,sum(amt) FILTER(side=3) c,count(*) FILTER(side=1) n,
 string_agg(id::VARCHAR,',' ORDER BY id) ids FROM src GROUP BY ent,k,ccy)
 SELECT ent,k,ccy,a,b,c,a-b,a-c,CASE WHEN n>1 THEN '合同键重复，待复核' WHEN a IS NULL OR b IS NULL OR c IS NULL THEN '缺少匹配，待复核' WHEN a<>b OR a<>c THEN '存在差异' ELSE '金额相符' END,ids FROM sums ORDER BY ent,k,ccy".into(),
 _=>bail!("未授权的计算操作")
 };
    Ok(q)
}

pub fn run(exe: &Path, dir: &Path, p: &Plan) -> Result<usize> {
    let q = query(p)?;
    let sql=format!("SET threads=2; SET memory_limit='1GiB'; SET temp_directory='swap';
 SET max_temp_directory_size='2GiB';
 SET autoinstall_known_extensions=false; SET autoload_known_extensions=false;
 SET allowed_paths=['in.csv','out.csv']; SET enable_external_access=false; SET lock_configuration=true;
 CREATE TEMP VIEW src AS SELECT * FROM read_csv('in.csv',auto_detect=false,header=true,delim=',',quote='\"',escape='\"',columns={{'id':'BIGINT','ent':'VARCHAR','k':'VARCHAR','ccy':'VARCHAR','amt':'DECIMAL(38,6)','ts':'BIGINT','x':'VARCHAR','side':'INTEGER'}});
 COPY ({q}) TO 'out.csv' (FORMAT CSV, HEADER);
 ");
    let mut child = Command::new(exe)
        .args(["-batch", "-no-init", "-bail", "-no-agent", ":memory:"])
        .current_dir(dir)
        .creation_flags(0x08000000)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::from(std::fs::File::create(dir.join("error.log"))?))
        .spawn()?;
    let start = Instant::now();
    let r = (|| -> Result<usize> {
        child.stdin.take().unwrap().write_all(sql.as_bytes())?;
        let mut peak = 0;
        loop {
            ensure!(!work::cancelled(), "计算已取消");
            if let Some(s) = child.try_wait()? {
                if !s.success() {
                    #[cfg(test)]
                    eprintln!("{:?}", std::fs::read_to_string(dir.join("error.log")));
                    bail!("计算未完成，请检查数据格式、可用内存及磁盘")
                }
                work::check()?;
                return Ok(peak);
            }
            let mut m = PROCESS_MEMORY_COUNTERS::default();
            if unsafe {
                GetProcessMemoryInfo(
                    HANDLE(child.as_raw_handle()),
                    &mut m,
                    std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
                )
            }
            .is_ok()
            {
                peak = peak.max(m.PeakWorkingSetSize >> 20);
            }
            ensure!(peak < 2560 && free_mb() > 384, "内存不足，已停止查询");
            ensure!(start.elapsed().as_secs() < 180, "查询超时，未交付部分结果");
            std::thread::sleep(Duration::from_millis(60))
        }
    })();
    if r.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    r
}
