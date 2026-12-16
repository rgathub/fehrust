use super::*;

#[test]
fn multiply_identity() {
    let id = windows_numerics::Matrix3x2::identity();
    let result = multiply_matrix3x2(id, id);
    assert_eq!(result.m11, 1.0);
    assert_eq!(result.m12, 0.0);
    assert_eq!(result.m21, 0.0);
    assert_eq!(result.m22, 1.0);
    assert_eq!(result.m31, 0.0);
    assert_eq!(result.m32, 0.0);
}

#[test]
fn multiply_with_identity() {
    let a = windows_numerics::Matrix3x2 {
        m11: 2.0,
        m12: 3.0,
        m21: 4.0,
        m22: 5.0,
        m31: 6.0,
        m32: 7.0,
    };
    let id = windows_numerics::Matrix3x2::identity();
    let result = multiply_matrix3x2(a, id);
    assert_eq!(result.m11, 2.0);
    assert_eq!(result.m12, 3.0);
    assert_eq!(result.m21, 4.0);
    assert_eq!(result.m22, 5.0);
    assert_eq!(result.m31, 6.0);
    assert_eq!(result.m32, 7.0);
}

#[test]
fn multiply_known_values() {
    let a = windows_numerics::Matrix3x2 {
        m11: 1.0,
        m12: 2.0,
        m21: 3.0,
        m22: 4.0,
        m31: 5.0,
        m32: 6.0,
    };
    let b = windows_numerics::Matrix3x2 {
        m11: 7.0,
        m12: 8.0,
        m21: 9.0,
        m22: 10.0,
        m31: 11.0,
        m32: 12.0,
    };
    let result = multiply_matrix3x2(a, b);
    assert_eq!(result.m11, 25.0);
    assert_eq!(result.m12, 28.0);
    assert_eq!(result.m21, 57.0);
    assert_eq!(result.m22, 64.0);
    assert_eq!(result.m31, 100.0);
    assert_eq!(result.m32, 112.0);
}
