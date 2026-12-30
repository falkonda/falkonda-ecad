//! The table as a file for spreadsheets, and back.

use crate::{Change, Table};

const PARTS: &str = "Parts";

fn quoted(cell: &str) -> String {
    if cell.contains([',', ';', '"', '\n', '\r', '\t']) || cell.starts_with(' ') || cell.ends_with(' ') {
        format!("\"{}\"", cell.replace('"', "\"\""))
    } else {
        cell.to_owned()
    }
}

/// One line for each row. Where parts of a row differ, the cell says `<different>` and is not read back.
pub fn write_csv(table: &Table) -> String {
    let mut out = String::new();
    let mut line = |cells: Vec<String>| {
        out += &cells.iter().map(|c| quoted(c)).collect::<Vec<_>>().join(",");
        out.push('\n');
    };
    line(std::iter::once(PARTS.to_owned()).chain(table.columns.iter().cloned()).collect());
    for r in &table.rows {
        let cells = r.cells.iter().map(|c| c.clone().unwrap_or(DIFFERENT.to_owned()));
        line(std::iter::once(r.names.join(" ")).chain(cells).collect());
    }
    out
}

const DIFFERENT: &str = "<different>";

/// What a file asks for. Its first column names the parts. Commas, semicolons and tabs are known.
pub fn read_csv(text: &str) -> Result<Vec<Change>, String> {
    let text = text.trim_start_matches('\u{feff}');
    let first = text.lines().next().unwrap_or_default();
    let count = |c: char| first.matches(c).count();
    let between = [',', ';', '\t'].into_iter().max_by_key(|c| count(*c)).unwrap_or(',');
    let mut rows = split(text, between).into_iter().filter(|r| r.iter().any(|c| !c.is_empty()));
    let head = rows.next().ok_or("the file is empty")?;
    if head.first().map(|h| h.trim()) != Some(PARTS) {
        return Err(format!("the first column has to be called {PARTS}"));
    }
    let mut out = Vec::new();
    for row in rows {
        let names: Vec<String> =
            row[0].split([' ', ',', ';']).filter(|n| !n.is_empty()).map(str::to_owned).collect();
        for (column, text) in head.iter().zip(&row).skip(1).filter(|(c, t)| !c.is_empty() && *t != DIFFERENT) {
            crate::fits(column, text).map_err(|e| format!("{}: {e}", names.join(" ")))?;
            out.push(Change { names: names.clone(), column: column.clone(), text: text.clone() });
        }
    }
    Ok(out)
}

/// The cells of each line. Also for what a spreadsheet puts on the clipboard.
pub fn split(text: &str, between: char) -> Vec<Vec<String>> {
    let mut rows = vec![vec![String::new()]];
    let mut chars = text.chars().peekable();
    let mut inside = false;
    while let Some(c) = chars.next() {
        let row = rows.last_mut().expect("there is always a row");
        let cell = row.last_mut().expect("a row always has a cell");
        match c {
            '"' if inside && chars.peek() == Some(&'"') => {
                chars.next();
                cell.push('"');
            }
            '"' if inside => inside = false,
            '"' if cell.is_empty() => inside = true,
            c if inside => cell.push(c),
            c if c == between => row.push(String::new()),
            '\r' => {}
            '\n' => rows.push(vec![String::new()]),
            c => cell.push(c),
        }
    }
    if rows.last().is_some_and(|r| r.iter().all(String::is_empty)) {
        rows.pop();
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Row;

    #[test]
    fn what_is_written_comes_back() {
        let names = vec!["R1".to_owned(), "R2".to_owned()];
        let cells = vec![Some("10k, 1 %".to_owned()), None, Some("say \"hi\"\nthere".to_owned())];
        let columns = ["Value", "MPN", "Note"].map(str::to_owned).to_vec();
        let table = Table { columns, rows: vec![Row { names: names.clone(), cells }] };
        let text = write_csv(&table);
        let back = read_csv(&text).unwrap();
        let change = |column: &str, text: &str| Change { names: names.clone(), column: column.to_owned(), text: text.to_owned() };
        assert_eq!(back, [change("Value", "10k, 1 %"), change("Note", "say \"hi\"\nthere")]);
        // As a German spreadsheet writes it.
        assert_eq!(read_csv("\u{feff}Parts;Value\r\nR1;4,7k\r\n").unwrap()[0].text, "4,7k");
        assert!(read_csv("Name,Value\nR1,1k\n").is_err());
        assert!(read_csv("Parts,Fitted\nR1,maybe\n").is_err());
    }
}
