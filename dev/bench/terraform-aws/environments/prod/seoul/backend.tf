terraform {
  backend "s3" {
    key          = "podbag/terraform-aws/prod/seoul/terraform.tfstate"
    encrypt      = true
    use_lockfile = true
  }
}
