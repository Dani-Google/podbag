terraform {
  backend "s3" {
    key          = "podbag/terraform-aws/dev/seoul/terraform.tfstate"
    encrypt      = true
    use_lockfile = true
  }
}
