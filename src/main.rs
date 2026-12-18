use mote_catalog::Catalog;
fn run() -> Result<(), String> {
    let c = Catalog::bundled()?;
    let args: Vec<_> = std::env::args().skip(1).collect();
    let query = match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["providers", "list"] => "",
        ["search", q] => q,
        ["plan", ids @ ..] if !ids.is_empty() => {
            let specs = c.plan_many(&ids.iter().map(|s| (*s).to_string()).collect::<Vec<_>>())?;
            println!("仅预览，不执行安装：{}", specs.join(" "));
            return Ok(());
        }
        _ => {
            return Err(
                "用法：motectl providers list | search <关键词> | plan <应用 ID>...".into(),
            );
        }
    }
    .to_string();
    for a in c.search(&query) {
        println!(
            "{}\t{}\t{}\t{}{}",
            a.provides,
            a.id,
            a.description,
            a.source,
            if a.pending { "（待验证）" } else { "" }
        )
    }
    Ok(())
}
fn main() {
    if let Err(e) = run() {
        eprintln!("{e}");
        std::process::exit(1)
    }
}
