/// 普通输入框与分块续排共用行号查询。
pub(crate) trait Starts {
    /// 已确定的行数。
    fn count(&self) -> usize;
    /// 指定行的起始偏移。
    fn at(&self, index: usize) -> Option<usize>;
}
impl Starts for Vec<usize> {
    fn count(&self) -> usize {
        self.len()
    }
    fn at(&self, i: usize) -> Option<usize> {
        self.get(i).copied()
    }
}
