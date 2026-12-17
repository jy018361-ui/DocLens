use super::*;
use crate::document::Index;
fn doc(key: &str, body: &str) -> Source {
    Source {
        name: key.into(),
        key: key.into(),
        sections: vec![Section {
            label: "工作表".into(),
            kind: "表格".into(),
            text: body.into(),
            index: Index {
                row: 4,
                col: 3,
                rows: body.lines().count(),
                ..Default::default()
            },
            ..Default::default()
        }],
    }
}
fn perform(c: &mut Connection, docs: &[Source], p: &Plan) -> Result<Value> {
    schema(c)?;
    let snap = docs.iter().map(|d| (&d.name, &d.key)).collect::<Vec<_>>();
    c.execute(
        "INSERT OR REPLACE INTO jobs VALUES('job','a',?,?,'执行',NULL)",
        params![serde_json::to_string(&snap)?, serde_json::to_string(p)?],
    )?;
    execute(
        c,
        "job",
        p,
        docs,
        Path::new("../assets/duckdb.exe").canonicalize()?.as_path(),
        None,
    )
}
fn repeat() -> Plan {
    Plan {
        op: "repeat".into(),
        min: 3,
        days: 7,
        inputs: vec![Input {
            doc: 1,
            part: 1,
            header: 1,
            key: 1,
            amount: 2,
            date: 3,
            currency: 4,
            entity: 5,
            status: 6,
            ..Default::default()
        }],
        columns: vec![7, 1, 2],
        ..Default::default()
    }
}
#[test]
fn windows_and_evidence() -> Result<()> {
    let mut text = "供应商编号\t金额\t日期\t币种\t付款主体\t状态\t单号".to_string();
    for (k, days) in [
        ("a", vec![1, 4, 7]),
        ("b", vec![1, 4, 8]),
        ("c", vec![1, 4, 7, 8]),
        ("d", vec![1, 1, 1]),
    ] {
        for day in days {
            text.push_str(&format!(
                "\n{k}\t10.01\t2026-01-{day:02}\tCNY\t甲\t成功\t0001"
            ))
        }
    }
    text.push_str("\na\t10.01\t2026-01-07\tUSD\t甲\t正常\t12\na\t10.01\t2026-01-07\tCNY\t乙\t正常\t13\na\t10.01\t2026-01-07\tCNY\t甲\t取消\t14\n\t10.01\t2026-01-07\tCNY\t甲\t正常\t15\na\t?\t2026-01-07\tCNY\t甲\t正常\t16\na\t10.01\t2026-02-29\tCNY\t甲\t正常\t17\na\t-10.01\t2026-01-07\tCNY\t甲\t正常\t18");
    let docs = [doc("A", &text)];
    let mut p = repeat();
    let mut c = Connection::open_in_memory()?;
    let v = perform(&mut c, &docs, &p)?;
    assert_eq!(v["total"], 10);
    assert_eq!(v["exceptions"], 5);
    assert_eq!(v["matched"]["记录 · CNY"], "100.1");
    let view = page(&c, "job", 0, 0, "", None)?;
    assert!(view["rows"][4][1][4].as_str().unwrap().contains(" / "));
    assert!(view["rows"][0][1][0].as_str().unwrap().contains("第 5 行"));
    assert_eq!(page(&c, "job", 0, 0, "0001", None)?["count"], 10);
    assert_eq!(page(&c, "job", 0, 0, "", Some(1))?["rows"][0][2], 1);
    assert!(authorize(&c, "job", "a", &[]).is_err());
    assert!(authorize(&c, "job", "a", &[("A".into(), "changed".into())]).is_err());
    assert!(authorize(&c, "job", "b", &[("A".into(), "A".into())]).is_err());
    assert!(authorize(&c, "job", "a", &[("A".into(), "A".into())]).is_ok());
    p.inputs.push(p.inputs[0].clone());
    assert!(validate(&p, &docs).is_err());
    p.inputs.pop();
    let dir = tempfile::tempdir()?;
    assert_eq!(
        export(&c, "job", &v, false, &dir.path().join("测试.xlsx"), None, 4)?,
        3
    );
    assert_eq!(
        export(&c, "job", &v, true, &dir.path().join("复核.xlsx"), None, 50)?,
        1
    );
    p.days = 0;
    p.hours = 168;
    let timed = [doc(
        "A",
        "供应商\t金额\t日期\t币种\t主体\t状态\t编号\n01\t1\t2026-01-01 09:00\tCNY\t甲\t成功\t1\n01\t1\t2026-01-04 09:00\tCNY\t甲\t成功\t2\n01\t1\t2026-01-08 09:00\tCNY\t甲\t成功\t3",
    )];
    assert_eq!(perform(&mut c, &timed, &p)?["total"], 3);
    Ok(())
}
#[test]
fn reconciliation_and_other_plans() -> Result<()> {
    let mut c = Connection::open_in_memory()?;
    let mut docs = [
        doc("合同", "键\t金额\n001\t100\n002\t30\n002\t30"),
        doc("发票", "键\t金额\n001\t60\n001\t40\n003\t22"),
        doc("付款", "键\t金额\n001\t30\n001\t70\n001\t2\n001\t-2"),
    ];
    let mut p = Plan {
        op: "reconcile".into(),
        inputs: (1..=3)
            .map(|doc| Input {
                doc,
                part: 1,
                role: doc as u8,
                header: 1,
                key: 1,
                amount: 2,
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    };
    assert_eq!(perform(&mut c, &docs, &p)?["total"], 3);
    let v = page(&c, "job", 0, 0, "", None)?;
    for i in 3..6 {
        assert_eq!(v["rows"][0][1][i], "100")
    }
    assert_eq!(v["rows"][0][1][8], "金额相符");
    assert_eq!(v["rows"][1][1][8], "合同键重复，待复核");
    assert_eq!(v["rows"][2][1][8], "缺少匹配，待复核");
    assert_eq!(page(&c, "job", 0, 0, "", Some(1))?["count"], 7);
    docs[0].sections[0].kind = "OCR".into();
    docs[0].sections[0].text = "合同编号001 金额100元".into();
    p.inputs[0].facts.push(Fact {
        key: "001".into(),
        amount: "100".into(),
        quote: "合同编号001 金额100元".into(),
        ..Default::default()
    });
    assert_eq!(perform(&mut c, &docs, &p)?["total"], 2);
    p.inputs[0].facts[0].amount = "999".into();
    assert_eq!(perform(&mut c, &docs, &p)?["exceptions"], 1);
    let docs = [doc(
        "表",
        "键\t金额\t日期\t分类\n001\t12.34\t2026-10-01\t甲\n001\t12.34\t2026-09-01\t甲\n001\t0.1\t2026-09-30\t乙",
    )];
    p.inputs.truncate(1);
    let i = &mut p.inputs[0];
    i.facts.clear();
    i.role = 0;
    i.date = 3;
    i.extra = 4;
    p.min = 2;
    p.as_of = "2026-12-31".into();
    for (op, count) in [
        ("group", 2),
        ("rows", 3),
        ("pivot", 1),
        ("aging", 3),
        ("duplicates", 2),
    ] {
        p.op = op.into();
        assert_eq!(perform(&mut c, &docs, &p)?["total"], count, "{op}");
    }
    p.op = "rows".into();
    p.inputs[0].filters.push(Filter {
        col: 3,
        op: "from".into(),
        value: "2026-10-01".into(),
    });
    assert_eq!(perform(&mut c, &docs, &p)?["total"], 1);
    assert!(parse::<Plan>(r#"{"op":"rows","sql":"SELECT 1"}"#).is_err());
    Ok(())
}
#[test]
#[ignore = "10 万行全量计算和 Excel 回读"]
fn ledger_100k() -> Result<()> {
    use std::fmt::Write;
    let mut s = String::from("供应商\t金额\t日期\t币种\t主体\t状态\t单号");
    let mut gold = vec![];
    for n in 0..100000 {
        let ccy = if n % 2 == 0 { "CNY" } else { "USD" };
        let key = if n < 30000 {
            gold.push(format!("{n:08}"));
            n / 6
        } else {
            n
        };
        write!(s, "\n{key}\t0.01\t2026-01-01\t{ccy}\t甲\t成功\t{n:08}")?;
    }
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("audit.sqlite");
    let docs = [doc("bank", &s)];
    let v = perform(&mut Connection::open(&path)?, &docs, &repeat())?;
    let c = Connection::open(&path)?;
    assert_eq!(v["total"], 30000);
    for ccy in ["CNY", "USD"] {
        assert_eq!(v["matched"][format!("记录 · {ccy}")], "150");
        assert_eq!(v["totals"][format!("记录 · {ccy}")], "500")
    }
    let mut stmt =
        c.prepare("SELECT json_extract(body,'$[1]') FROM items WHERE kind=0 ORDER BY n")?;
    let ids = stmt
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    assert_eq!(ids, gold);
    assert_eq!(
        page(&c, "job", 0, 749, "", None)?["rows"][39][1][1],
        "00029999"
    );
    export(
        &c,
        "job",
        &v,
        false,
        &dir.path().join("全部.xlsx"),
        None,
        1048575,
    )?;
    Ok(())
}
#[test]
#[ignore = "取消测试需要串行运行"]
fn source_metadata_and_cancel() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut wb = rust_xlsxwriter::Workbook::new();
    wb.add_worksheet()
        .write_string(4, 3, "编号")?
        .write_string(4, 4, "金额")?
        .write_string(5, 3, "001")?
        .write_number(5, 4, 0.25)?
        .write_string(6, 3, "注\n释")?;
    let path = temp.path().join("偏移.xlsx");
    wb.save(&path)?;
    let d = crate::document::recognize(
        &path,
        temp.path(),
        work::db(&temp.path().join("data.sqlite"))?,
        None,
    )?;
    let s = &d.sections[0];
    assert_eq!(s.index.row, 5);
    assert_eq!(evidence::column(s.index.col), "D");
    assert_eq!(s.index.types[1], "SN");
    assert_eq!(s.index.originals["2:0"], "注\n释");
    let old: Section =
        serde_json::from_str(r#"{"label":"旧","kind":"表格","text":"001","warning":""}"#)?;
    assert_eq!(old.index.row, 0);
    let mut c = Connection::open_in_memory()?;
    let mut p = repeat();
    p.op = "rows".into();
    p.columns.clear();
    p.inputs[0] = Input {
        doc: 1,
        part: 1,
        header: 1,
        ..Default::default()
    };
    let docs = [d];
    let v = perform(&mut c, &docs, &p)?;
    let file = temp.path().join("protected.xlsx");
    std::fs::write(&file, "old")?;
    work::control(2);
    let cancel = export(&c, "job", &v, false, &file, None, 50);
    let fail = perform(&mut c, &docs, &p);
    work::control(0);
    assert!(fail.is_err() && cancel.is_err());
    assert_eq!(std::fs::read_to_string(file)?, "old");
    assert!(authorize(&c, "job", "a", &[]).is_err());
    Ok(())
}
#[test]
fn coverage_and_scope() {
    let mut d = doc("pdf", "证据段落");
    d.sections[0].kind = "OCR".into();
    d.sections = vec![d.sections[0].clone(); 200];
    let v = evidence::citations(&[d], "[1.200]「证据段落」\n[1.1]「虚构原文」");
    assert_eq!(v["coverage"].as_array().unwrap().len(), 200);
    assert_eq!(v["refs"][0][1], "原文命中");
    assert_eq!(v["refs"][1][1], "待复核");
}
