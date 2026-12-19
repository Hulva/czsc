//! 线段对象（优化 #6：线段层最小实现）。
//!
//! 线段由至少 3 笔构成、以特征序列分型确认结束；构造见 `analyze::segment::build_xd_list`。

use super::{bi::BI, direction::Direction};
#[cfg(feature = "python")]
use crate::utils::common::create_naive_pandas_timestamp;
use chrono::{DateTime, Utc};
use derive_builder::Builder;
#[cfg(feature = "python")]
use parking_lot::RwLock;
#[cfg(feature = "python")]
use pyo3::types::PyDict;
#[cfg(feature = "python")]
use pyo3::{Py, PyAny, PyResult, Python, pyclass, pymethods};
#[cfg(feature = "python")]
use pyo3_stub_gen::derive::{gen_stub_pyclass, gen_stub_pymethods};
#[cfg(feature = "python")]
use std::sync::Arc;

/// 线段
#[cfg_attr(feature = "python", gen_stub_pyclass)]
#[cfg_attr(feature = "python", pyclass(from_py_object, module = "czsc._native"))]
#[derive(Debug, Clone, Builder, serde::Serialize, serde::Deserialize)]
pub struct XD {
    pub symbol: String,
    /// 段内笔序列（含首尾笔）
    pub bis: Vec<BI>,
    /// 段开始时间（首笔起点分型时间）
    pub sdt: DateTime<Utc>,
    /// 段结束时间（末笔终点分型时间）
    pub edt: DateTime<Utc>,
    pub direction: Direction,
    /// 段内最高点（成员笔极值）
    pub high: f64,
    /// 段内最低点
    pub low: f64,
    #[cfg(feature = "python")]
    #[serde(skip)]
    #[builder(default = "Arc::new(RwLock::new(None))")]
    pub cache: Arc<RwLock<Option<Py<PyDict>>>>,
}

impl XD {
    /// 段内笔数
    pub fn len(&self) -> usize {
        self.bis.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bis.is_empty()
    }
}

#[cfg(feature = "python")]
#[cfg_attr(feature = "python", gen_stub_pymethods)]
#[cfg_attr(feature = "python", pymethods)]
impl XD {
    /// 段开始时间
    #[getter]
    pub fn sdt<'py>(&self, py: Python<'py>) -> PyResult<Py<PyAny>> {
        create_naive_pandas_timestamp(py, self.sdt)
    }

    /// 段结束时间
    #[getter]
    pub fn edt<'py>(&self, py: Python<'py>) -> PyResult<Py<PyAny>> {
        create_naive_pandas_timestamp(py, self.edt)
    }

    /// 段方向（HULV-88 门2 对账/诊断用）
    #[getter]
    pub fn direction(&self) -> Direction {
        self.direction
    }

    /// 段区间高点（含区间内所有笔）
    #[getter]
    pub fn high(&self) -> f64 {
        self.high
    }

    /// 段区间低点
    #[getter]
    pub fn low(&self) -> f64 {
        self.low
    }

    /// 段内笔数
    #[getter]
    pub fn len_bis(&self) -> usize {
        self.bis.len()
    }

    pub fn __repr__(&self) -> String {
        let dir = match self.direction {
            Direction::Up => "向上",
            Direction::Down => "向下",
        };
        format!(
            "XD({} {} ~ {} {}笔 高{:.2} 低{:.2})",
            dir,
            self.sdt.format("%Y-%m-%d %H:%M"),
            self.edt.format("%Y-%m-%d %H:%M"),
            self.bis.len(),
            self.high,
            self.low
        )
    }

    /// 就地缓存任意计算结果（对齐 BI/ZS 的 set_cache 语义）
    pub fn set_cache(&self, dict: Py<PyDict>) {
        let mut cache_write = self.cache.write();
        *cache_write = Some(dict);
    }
}
