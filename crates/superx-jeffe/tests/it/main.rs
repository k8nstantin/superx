//! What superx-jeffe does, proved against the locked schema: in memory, or on
//! a scratch server when `SUPERX_JEFFE_TEST_SERVER` names one. The numbers are
//! those of the element tests of specs/kernel/624_superx_jeffe.xml.

#[cfg(test)]
mod common;
#[cfg(test)]
mod gate;
#[cfg(test)]
mod lines;
#[cfg(test)]
mod names;
#[cfg(test)]
mod quiet;
#[cfg(test)]
mod reads;
#[cfg(test)]
mod same_rows;
#[cfg(test)]
mod seam;
#[cfg(test)]
mod seeding;
#[cfg(test)]
mod server;
#[cfg(test)]
mod writes;
