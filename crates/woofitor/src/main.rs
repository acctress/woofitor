use woofitor_core::*;

fn edit(start: usize, end: usize, text: &str) -> Edit {
    Edit {
        start,
        end,
        text: text.into(),
    }
}

fn main() {
    let mut buf = Buffer::new("hello world");
    println!("old buffer: {}", buf);
    
    let old = buf.apply(edit(6, 11, "batata ide")).unwrap();
    println!("old edit: {}", old);
    println!("new buffer: {}", buf);
    
}
