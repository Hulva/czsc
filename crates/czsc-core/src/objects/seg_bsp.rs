//! 段级买卖点对象（HULV-88 门2：段级一买 T1，A 路线）。
//!
//! 计算入口见 `analyze::seg_bsp::detect_seg_bsp1`；规则口径（chan.py
//! `BSPointList.cal` 段版移植）与文档化偏差见该模块头注释。

#[cfg(feature = "python")]
use crate::utils::common::create_naive_pandas_timestamp;
use chrono::{DateTime, Utc};
#[cfg(feature = "python")]
use pyo3::{Py, PyAny, PyResult, Python, pyclass, pymethods};
#[cfg(feature = "python")]
use pyo3_stub_gen::derive::{gen_stub_pyclass, gen_stub_pymethods};

/// 段级一买（T1）事件
#[cfg_attr(feature = "python", gen_stub_pyclass)]
#[cfg_attr(feature = "python", pyclass(from_py_object, module = "czsc._native"))]
#[derive(Debug, Clone)]
pub struct SegBSP {
    /// 事件时点 = 离开段（段段末段）末分型时间
    pub dt: DateTime<Utc>,
    /// 离开段起点时间（与 dt 构成事件身份键，供重放差集使用）
    pub seg_sdt: DateTime<Utc>,
    /// 买点 = 离开段方向向下
    pub is_buy: bool,
    /// 背驰率 = 出段 slope / 进段 slope（越小越背驰）
    pub divergence_rate: f64,
    /// 触发段中枢区间下沿（诊断）
    pub zs_low: f64,
    /// 触发段中枢区间上沿（诊断）
    pub zs_high: f64,
}

#[cfg(feature = "python")]
#[cfg_attr(feature = "python", gen_stub_pymethods)]
#[cfg_attr(feature = "python", pymethods)]
impl SegBSP {
    /// 事件时点
    #[getter]
    pub fn dt<'py>(&self, py: Python<'py>) -> PyResult<Py<PyAny>> {
        create_naive_pandas_timestamp(py, self.dt)
    }

    /// 离开段起点时间
    #[getter]
    pub fn seg_sdt<'py>(&self, py: Python<'py>) -> PyResult<Py<PyAny>> {
        create_naive_pandas_timestamp(py, self.seg_sdt)
    }

    /// 是否买点
    #[getter]
    pub fn is_buy(&self) -> bool {
        self.is_buy
    }

    /// 背驰率（出段 slope / 进段 slope）
    #[getter]
    pub fn divergence_rate(&self) -> f64 {
        self.divergence_rate
    }

    /// 段中枢下沿
    #[getter]
    pub fn zs_low(&self) -> f64 {
        self.zs_low
    }

    /// 段中枢上沿
    #[getter]
    pub fn zs_high(&self) -> f64 {
        self.zs_high
    }

    pub fn __repr__(&self) -> String {
        format!(
            "SegBSP({} {} 段{}~{} 背驰率{:.3} ZS[{:.2},{:.2}])",
            if self.is_buy { "买" } else { "卖" },
            self.dt.format("%Y-%m-%d %H:%M"),
            self.seg_sdt.format("%Y-%m-%d"),
            self.dt.format("%Y-%m-%d"),
            self.divergence_rate,
            self.zs_low,
            self.zs_high
        )
    }
}
